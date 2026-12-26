//! How far the world is from being drawn, and what to tell the player
//! meanwhile.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Loading {
    /// The figures and models are downloading: how much is here, in percent.
    Files(u32),
    /// They are here, and the graphics are starting.
    Graphics,
    Ready,
    /// A download failed, and why.
    NoFiles(String),
    /// The browser cannot draw, and why.
    NoGraphics(String),
}

impl Loading {
    /// `loaded` bytes of `total`. It only says 100 once everything is here.
    pub fn files(loaded: usize, total: usize) -> Loading {
        Loading::Files(u32::try_from(loaded * 100 / total.max(1)).unwrap_or(100).min(100))
    }

    pub fn failed(&self) -> bool {
        matches!(self, Loading::NoFiles(_) | Loading::NoGraphics(_))
    }

    /// What the player reads over the empty scene.
    pub fn notice(&self) -> Option<String> {
        match self {
            Loading::Files(percent) => Some(format!("Loading the world… {percent}%")),
            Loading::Graphics => Some("Drawing the world…".into()),
            Loading::Ready => None,
            Loading::NoFiles(_) => Some("The world did not load. Check your connection, then try again.".into()),
            Loading::NoGraphics(_) => Some("This browser cannot draw the world. Update it, or open this link in another browser.".into()),
        }
    }

    /// The same for the corner readout and the test hook, with the reason.
    pub fn status(&self) -> String {
        match self {
            Loading::Files(_) => "loading models".into(),
            Loading::Graphics => "starting graphics".into(),
            Loading::Ready => "ready".into(),
            Loading::NoFiles(why) => format!("models unavailable: {why}"),
            Loading::NoGraphics(why) => format!("unavailable: {why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_counts_up_to_the_whole_download() {
        let at = |loaded| Loading::files(loaded, 13_000_000).notice().unwrap();
        assert_eq!(at(0), "Loading the world… 0%");
        assert_eq!(at(6_500_000), "Loading the world… 50%");
        assert_eq!(at(12_999_999), "Loading the world… 99%");
        assert_eq!(at(13_000_000), "Loading the world… 100%");
        assert_eq!(at(14_000_000), "Loading the world… 100%");
    }

    #[test]
    fn only_a_world_on_screen_says_nothing() {
        assert_eq!(Loading::Ready.notice(), None);
        for l in [Loading::Files(3), Loading::Graphics, Loading::NoFiles("x".into()), Loading::NoGraphics("x".into())] {
            assert!(l.notice().is_some(), "{l:?}");
        }
    }
}
