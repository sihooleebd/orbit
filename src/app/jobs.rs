//! Work done on other threads: lyrics lookups, tag writes and language detection report back through one channel; downloads run yt-dlp.

use super::*;

impl App {
    pub(super) fn drain_done(&mut self) {
        while let Ok(done) = self.done_rx.try_recv() {
            self.dirty = true;
            match done {
                Done::Lyrics { path, result, asked } => {
                    if self.lyrics_lookup.as_ref() == Some(&path) {
                        self.lyrics_lookup = None;
                    }
                    if let Ok(Some(found)) = &result {
                        self.note_language(&path, lang::detect(&found.plain_text()));
                    }
                    if self.now_playing().is_none_or(|t| t.path != path) {
                        continue; // saved next to its file, if found: it loads when the track plays again
                    }
                    match result {
                        Ok(Some(found)) => {
                            self.lyrics = Some(found);
                            self.lyrics_scroll = 0;
                            self.lyrics_manual = None;
                            if asked {
                                self.flash("lyrics from lrclib.net", MsgKind::Ok);
                            }
                        }
                        Ok(None) if asked => self.flash("no lyrics for this track on lrclib.net", MsgKind::Info),
                        Err(e) if asked => self.flash(format!("lyrics lookup failed: {e}"), MsgKind::Error),
                        _ => {}
                    }
                }
                Done::Languages(found) => {
                    self.langs_running = false;
                    if let Some(langs) = self.langs.as_mut() {
                        // what lyrics taught meanwhile stays
                        for (path, code) in &found {
                            if !langs.has(path) {
                                langs.set(path, *code);
                            }
                        }
                        self.langs_dirty = true;
                        self.save_languages();
                    }
                }
                Done::Tags { saved, errors } => {
                    match errors.as_slice() {
                        [] => self.flash(format!("saved tags of {}", crate::library::plural(saved, "track")), MsgKind::Ok),
                        [e] => self.flash(format!("couldn't save {e}"), MsgKind::Error),
                        [e, rest @ ..] => self.flash(format!("couldn't save {e} (+{} more)", rest.len()), MsgKind::Error),
                    }
                    self.rescan(true);
                }
            }
        }
    }

    pub(super) fn start_download(&mut self, url: &str, folder: Option<String>) -> Result<String, String> {
        if self.download.is_some() {
            return Err("a download is already running".into());
        }
        if !download::available() {
            return Err("download needs yt-dlp on your PATH (https://github.com/yt-dlp/yt-dlp)".into());
        }
        let root = self.cfg.music_dirs().into_iter().next().ok_or("no music folder to download into, see [library] dirs")?;
        let folder = folder.unwrap_or_else(|| "Downloads".into());
        if folder.contains(['/', '\\']) || folder == ".." {
            return Err(format!("download: \"{folder}\" must be a folder name, not a path"));
        }
        let into = root.join(&folder).display().to_string();
        self.download = Some(download::spawn(root, folder, url.into()));
        self.download_progress = Some((0, 0));
        Ok(format!("downloading into {into}…"))
    }

    pub(super) fn drain_download(&mut self) {
        let Some(rx) = &self.download else { return };
        let result = loop {
            match rx.try_recv() {
                Ok(DownloadMsg::Progress(done, total)) => self.download_progress = Some((done, total)),
                Ok(DownloadMsg::Done(r)) => break r,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => break Err("it stopped unexpectedly".into()),
            }
            self.dirty = true;
        };
        self.download = None;
        self.download_progress = None;
        match result {
            Ok(()) => {
                self.rescan(false);
                self.flash("download finished, adding it to the library…", MsgKind::Ok);
            }
            Err(e) => self.flash(format!("download failed: {e}"), MsgKind::Error),
        }
    }
}
