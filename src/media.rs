//! OS media controls: hardware media keys and the system "Now Playing" panel (macOS Control
//! Center / lock screen, MPRIS on Linux), via [`souvlaki`].

use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};

use crate::command::{Command, SeekTarget};

pub struct Media {
    controls: MediaControls,
    rx: Receiver<Command>,
}

impl Media {
    /// None when the platform service isn't there (no D-Bus session, ...): orbit runs without it.
    pub fn new(seek_step: Duration) -> Option<Media> {
        let config = PlatformConfig { display_name: "Orbit", dbus_name: "orbit", hwnd: None };
        let mut controls = MediaControls::new(config).ok()?;
        let (tx, rx) = mpsc::channel();
        controls
            .attach(move |event| {
                let cmd = match event {
                    MediaControlEvent::Toggle => Command::Toggle,
                    MediaControlEvent::Play => Command::Play(None),
                    MediaControlEvent::Pause => Command::Pause,
                    MediaControlEvent::Next => Command::Next,
                    MediaControlEvent::Previous => Command::Prev,
                    MediaControlEvent::Stop => Command::Stop,
                    MediaControlEvent::Seek(SeekDirection::Forward) => Command::Seek(SeekTarget::Forward(seek_step)),
                    MediaControlEvent::Seek(SeekDirection::Backward) => Command::Seek(SeekTarget::Backward(seek_step)),
                    MediaControlEvent::SeekBy(SeekDirection::Forward, d) => Command::Seek(SeekTarget::Forward(d)),
                    MediaControlEvent::SeekBy(SeekDirection::Backward, d) => Command::Seek(SeekTarget::Backward(d)),
                    MediaControlEvent::SetPosition(MediaPosition(d)) => Command::Seek(SeekTarget::Absolute(d)),
                    _ => return,
                };
                let _ = tx.send(cmd);
            })
            .ok()?;
        Some(Media { controls, rx })
    }

    /// Commands from media keys and the Now Playing panel since the last call.
    pub fn poll(&mut self) -> Vec<Command> {
        pump_runloop();
        self.rx.try_iter().collect()
    }

    /// Publish the playing track (None = stopped), with its cover from an image file.
    pub fn publish(&mut self, track: Option<(&str, &str, &str)>, paused: bool, pos: Duration, duration: Option<Duration>, cover: Option<&Path>) {
        let Some((title, artist, album)) = track else {
            let _ = self.controls.set_playback(MediaPlayback::Stopped);
            return;
        };
        let album = Some(album).filter(|a| !a.is_empty());
        let cover_url = cover.map(file_url);
        let metadata = MediaMetadata { title: Some(title), artist: Some(artist), album, duration, cover_url: cover_url.as_deref() };
        let _ = self.controls.set_metadata(metadata);
        let progress = Some(MediaPosition(pos));
        let _ = self.controls.set_playback(if paused { MediaPlayback::Paused { progress } } else { MediaPlayback::Playing { progress } });
    }
}

/// "file:///…" for `path`, percent-encoded but for unreserved characters and "/".
fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for &b in path.as_os_str().as_encoded_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// macOS delivers MPRemoteCommandCenter callbacks on the main run loop, which our event loop
/// (blocked in poll(2)) never runs: drain it briefly on every tick.
#[cfg(target_os = "macos")]
fn pump_runloop() {
    use core_foundation_sys::runloop::{CFRunLoopRunInMode, kCFRunLoopDefaultMode};
    const HANDLED_SOURCE: i32 = 2;
    for _ in 0..32 {
        // SAFETY: runs the current thread's run loop for at most one source, without waiting
        if unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 1) } != HANDLED_SOURCE {
            break;
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn pump_runloop() {}

#[cfg(test)]
mod tests {
    #[test]
    fn file_urls_are_percent_encoded() {
        assert_eq!(super::file_url(std::path::Path::new("/Users/a b/ça.jpg")), "file:///Users/a%20b/%C3%A7a.jpg");
    }
}
