//! Full speed for AMD graphics while a game runs.
//!
//! A light game leaves the chip at its lowest speed. Now and then a frame then
//! misses the refresh of the TV, its sound comes late, and that crackles.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Holds the speed up for as long as it exists.
pub struct Boost(PathBuf);
impl Boost {
    /// None without AMD graphics or without the right to change them. The udev
    /// rule in packaging/ gives that right to the video group.
    pub fn start() -> Option<Self> {
        Self::under(Path::new("/sys/class/drm"))
    }
    fn under(cards: &Path) -> Option<Self> {
        let file = fs::read_dir(cards)
            .ok()?
            .flatten()
            .filter(|card| {
                // Outputs are listed here too, like card1-HDMI-A-1.
                let name = card.file_name();
                let number = name.to_str().and_then(|n| n.strip_prefix("card"));
                number.is_some_and(|n| n.parse::<u8>().is_ok())
            })
            .map(|card| card.path().join("device/power_dpm_force_performance_level"))
            // Anything but auto was set by hand. Leave it alone.
            .find(|file| fs::read_to_string(file).is_ok_and(|level| level.trim() == "auto"))?;
        match fs::write(&file, "high") {
            Ok(()) => Some(Self(file)),
            Err(e) => {
                eprintln!("The graphics speed stays automatic: {e}");
                None
            }
        }
    }
}
impl Drop for Boost {
    fn drop(&mut self) {
        if let Err(e) = fs::write(&self.0, "auto") {
            eprintln!("The graphics speed stays high: {e}");
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speed_is_up_only_while_it_is_held() {
        let tmp = std::env::temp_dir().join(format!("rustron-boost-{}", std::process::id()));
        let card = |name: &str, level: &str| {
            let device = tmp.join(name).join("device");
            fs::create_dir_all(&device).unwrap();
            let file = device.join("power_dpm_force_performance_level");
            fs::write(&file, level).unwrap();
            file
        };
        assert!(Boost::under(&tmp.join("missing")).is_none());
        let output = card("card1-HDMI-A-1", "auto\n");
        assert!(Boost::under(&tmp).is_none());
        let by_hand = card("card0", "manual\n");
        assert!(Boost::under(&tmp).is_none());
        let file = card("card1", "auto\n");
        let boost = Boost::under(&tmp);
        assert!(boost.is_some());
        assert_eq!(fs::read_to_string(&file).unwrap(), "high");
        drop(boost);
        assert_eq!(fs::read_to_string(&file).unwrap(), "auto");
        assert_eq!(fs::read_to_string(&by_hand).unwrap(), "manual\n");
        assert_eq!(fs::read_to_string(&output).unwrap(), "auto\n");
        fs::remove_dir_all(&tmp).unwrap();
    }
}
