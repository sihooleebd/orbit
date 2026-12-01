//! The system Now Playing panel (Control Center, MPRIS): what is playing, its position and cover.

use super::*;

impl App {
    pub(super) fn serve_media(&mut self) {
        let Some(commands) = self.media.as_mut().map(Media::poll) else { return };
        for cmd in commands {
            self.run_quiet(cmd);
        }
    }

    /// Keep the system Now Playing panel in step: on a new track or play state, and after a seek
    /// (the position straying from where the panel's own clock has it).
    /// The playing track's cover (else its placeholder) as a JPEG in the cache folder, once it has
    /// loaded: the Now Playing panel takes covers as file URLs, and covers are often embedded.
    pub(super) fn export_media_cover(&mut self) {
        if self.media.is_none() {
            return;
        }
        let Some(track) = self.art.loaded_track().map(PathBuf::from) else { return };
        if self.media_cover.as_ref().is_some_and(|(t, _)| *t == track) {
            return;
        }
        if let Some(old) = self.media_cover.take().and_then(|(_, file)| file) {
            let _ = std::fs::remove_file(old);
        }
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        track.hash(&mut h);
        // a name per track: the panel loads the file after we hand it over, maybe after the next one
        let file = self.paths.cache_dir.join(format!("now-playing-{:016x}.jpg", h.finish()));
        let saved = self.art.cover_or_placeholder(512, &self.theme).save_with_format(&file, image::ImageFormat::Jpeg).is_ok();
        self.media_cover = Some((track, saved.then_some(file)));
        self.media_sent = None; // publish again, with the cover
    }

    pub(super) fn sync_media(&mut self) {
        if self.media.is_none() {
            return;
        }
        let (id, state, pos) = (self.engine.as_ref().and_then(Engine::current), self.play_state(), self.position());
        let in_step = self.media_sent.is_some_and(|(sent_id, sent_state, sent_pos, at)| {
            let expected = if sent_state == PlayState::Playing { sent_pos + at.elapsed().mul_f32(self.speed) } else { sent_pos };
            (sent_id, sent_state) == (id, state) && pos.abs_diff(expected) < Duration::from_secs(2)
        });
        if in_step {
            return;
        }
        self.media_sent = Some((id, state, pos, Instant::now()));
        let track = self.now_playing().filter(|_| state != PlayState::Stopped).map(|t| (t.title.clone(), t.artist.clone(), t.album.clone()));
        let duration = self.duration();
        let playing = self.now_playing().map(|t| t.path.clone());
        let cover = self.media_cover.as_ref().filter(|(t, _)| Some(t) == playing.as_ref()).and_then(|(_, file)| file.clone());
        if let Some(media) = self.media.as_mut() {
            let track = track.as_ref().map(|(t, a, al)| (t.as_str(), a.as_str(), al.as_str()));
            media.publish(track, state == PlayState::Paused, pos, duration, cover.as_deref());
        }
    }
}
