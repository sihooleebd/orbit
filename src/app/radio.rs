//! The radio: fingerprinting the library, picking what sounds alike, and the languages `radio sameLang` / `diffLang` keep to.

use super::*;

impl App {
    /// Detect, in the background, the language of every track that has none cached. Only with lyrics
    /// online: the language radio tells languages by lyrics, which that keeps coming in.
    pub(super) fn start_languages(&mut self) {
        if !self.cfg.lyrics.online || self.langs_running {
            return;
        }
        let Some(langs) = &self.langs else { return };
        let todo: Vec<Track> = self.lib.tracks.iter().filter(|t| !langs.has(&t.path)).cloned().collect();
        if todo.is_empty() {
            return;
        }
        self.langs_running = true;
        let (tx, cfg) = (self.done_tx.clone(), self.cfg.lyrics.clone());
        let _ = std::thread::Builder::new().name("languages".into()).spawn(move || {
            // a tag reader panicking on a broken file only loses that file's language
            let detect = |t: &Track| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lang::of_track(t, &cfg))).ok().flatten();
            let _ = tx.send(Done::Languages(todo.iter().map(|t| (t.path.clone(), detect(t))).collect()));
        });
    }

    /// What a track's lyrics say about its language (they know better than its title).
    pub(super) fn note_language(&mut self, path: &std::path::Path, code: Option<&'static str>) {
        let (Some(langs), Some(code)) = (self.langs.as_mut().filter(|_| self.cfg.lyrics.online), code) else { return };
        if langs.set(path, Some(code)) {
            self.langs_dirty = true;
        }
    }

    pub(super) fn save_languages(&mut self) {
        if let Some(langs) = self.langs.as_ref().filter(|_| self.langs_dirty) {
            let _ = langs.save(&self.paths.cache_dir.join(LANG_FILE));
            self.langs_dirty = false;
        }
    }

    /// The radio's language rule: same / other need lyrics online (that's how languages are told).
    pub(super) fn radio_language(&self) -> RadioLanguage {
        if self.cfg.lyrics.online { self.state.session.radio_language } else { RadioLanguage::Any }
    }

    /// Fingerprint, in the background, the tracks the radio hasn't heard yet.
    pub(super) fn start_analysis(&mut self) {
        let Some(f) = self.features.as_ref().filter(|_| self.analysis.is_none()) else { return };
        let todo: Vec<PathBuf> = self.lib.tracks.iter().map(|t| t.path.clone()).filter(|p| !f.has(p)).collect();
        if !todo.is_empty() {
            self.analysis_progress = Some((0, todo.len()));
            self.analysis = Some(crate::radio::spawn_analyze(todo));
        }
    }

    pub(super) fn drain_analysis(&mut self) {
        let (Some(rx), Some(features), Some((done, _))) = (&self.analysis, &mut self.features, &mut self.analysis_progress) else {
            return;
        };
        let before = *done;
        let finished = loop {
            match rx.try_recv() {
                Ok((path, v)) => {
                    features.insert(&path, v);
                    *done += 1;
                }
                Err(e) => break e == TryRecvError::Disconnected,
            }
        };
        if *done == before && !finished {
            return;
        }
        // checkpoints, so a long first analysis survives being killed
        if finished || before / 200 != *done / 200 {
            let _ = features.save(&self.paths.cache_dir.join(RADIO_FILE));
        }
        if finished {
            self.analysis = None;
            self.analysis_progress = None;
        }
        self.dirty = true;
    }

    /// Up to `k` tracks that sound most like `seeds`, nearest first.
    /// Up to `k` tracks that sound most like `seeds`, nearest first, in the languages the radio's
    /// language rule allows (any, when the seeds' language isn't known).
    pub(super) fn similar(&self, seeds: &[TrackId], k: usize) -> Vec<TrackId> {
        let Some(f) = &self.features else { return Vec::new() };
        let (rule, seed_langs) = self.radio_rule(seeds);
        let lang = |t: &Track| self.langs.as_ref().and_then(|l| l.get(&t.path));
        let pool: Vec<(TrackId, &[f32])> = self
            .lib
            .tracks
            .iter()
            .filter(|t| seeds.contains(&t.id) || rule.allows(&seed_langs, lang(t)))
            .filter_map(|t| Some((t.id, f.get(&t.path)?)))
            .collect();
        crate::radio::recommend(&pool, seeds, k)
    }

    /// The language rule that applies to a radio from `seeds`, and their languages.
    pub(super) fn radio_rule(&self, seeds: &[TrackId]) -> (RadioLanguage, Vec<&str>) {
        let mut langs: Vec<&str> = seeds.iter().filter_map(|id| self.langs.as_ref()?.get(&self.lib.get(*id)?.path)).collect();
        langs.sort_unstable();
        langs.dedup();
        let rule = if langs.is_empty() { RadioLanguage::Any } else { self.radio_language() };
        (rule, langs)
    }

    pub(super) fn smart_tracks(&self, kind: Smart) -> Vec<TrackId> {
        match kind {
            // what sounds like the last few tracks played and the most played ones
            Smart::Radio => {
                let mut seeds = playlist::smart_tracks(Smart::RecentlyPlayed, &self.lib, &self.state, 4);
                seeds.extend(playlist::smart_tracks(Smart::MostPlayed, &self.lib, &self.state, 2));
                self.similar(&seeds, RADIO_LEN)
            }
            kind => playlist::smart_tracks(kind, &self.lib, &self.state, 0),
        }
    }

    /// Queue the first seed, then what sounds most like all of them, and play (a seed that is
    /// already playing carries on).
    pub(super) fn start_radio(&mut self, seeds: Vec<TrackId>) -> Result<String, String> {
        self.need_engine()?;
        let Some(&first) = seeds.first() else { return Err("radio: select or play a track first".into()) };
        let similar = self.similar(&seeds, RADIO_LEN);
        if similar.is_empty() {
            return Err(match self.analysis_progress {
                Some((done, total)) => format!("radio: still listening to your library ({done}/{total})"),
                None => "radio: that audio couldn't be analysed".into(),
            });
        }
        let (rule, langs) = self.radio_rule(&seeds);
        let names = langs.iter().map(|c| lang::name(c)).collect::<Vec<_>>().join("/");
        let n = crate::library::plural(similar.len(), "track");
        let like = self.describe(&seeds);
        let reply = match (self.radio_language(), rule) {
            (RadioLanguage::Same, RadioLanguage::Same) => format!("radio: {n} in {names} like {like}"),
            (RadioLanguage::Other, RadioLanguage::Other) => format!("radio: {n} like {like}, none in {names}"),
            (RadioLanguage::Any, _) => format!("radio: {n} like {like}"),
            _ => format!("radio: {n} like {like} (its language isn't known yet, so any language)"),
        };
        let ids = std::iter::once(first).chain(similar).collect();
        if self.is_current(first) && self.play_state() != PlayState::Stopped {
            self.queue.set(ids, Some(0));
        } else {
            self.replace_queue_and_play(ids);
        }
        Ok(reply)
    }
}
