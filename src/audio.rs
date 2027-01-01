//! 面板、配置文件和 ASIO 协商共用同一组采样率和每通道采样数。
use crate::config;

pub const RATES: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
pub const SIZES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audio {
    pub hz: u32,
    pub smp: u32,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            hz: 48_000,
            smp: 256,
        }
    }
}

impl Audio {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace();
        let hz = parts.next()?.parse().ok()?;
        let smp = parts.next()?.parse().ok()?;
        (parts.next().is_none() && RATES.contains(&hz) && SIZES.contains(&smp))
            .then_some(Self { hz, smp })
    }

    pub fn load() -> Self {
        config("audio.txt")
            .ok()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    pub fn save(self) -> Result<(), &'static str> {
        let path = config("audio.txt")?;
        std::fs::create_dir_all(path.parent().unwrap())
            .map_err(|_| "Cannot create settings directory")?;
        std::fs::write(path, format!("{} {}\n", self.hz, self.smp))
            .map_err(|_| "Cannot save audio settings")
    }

    pub fn period_ns(self) -> f64 {
        self.smp as f64 * 1e9 / self.hz as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_supported_pairs_are_loaded() {
        assert_eq!(Audio::parse("48000 256\r\n"), Some(Audio::default()));
        for bad in ["", "0 64", "48000 77", "48000", "44100 512 1"] {
            assert_eq!(Audio::parse(bad), None);
        }
    }
}
