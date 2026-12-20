//! The sound outputs the user has used: the one picked by hand and, for each, its rate and buffer
//! (an ASIO card wants a small buffer, Bluetooth headphones a large one). Kept in audio_devices.txt next to the program.

const FILE: &str = "audio_devices.txt";

#[derive(Default, Clone)]
pub struct DevicePrefs {
    /// the output picked by hand; None = follow the system output
    pub pinned: Option<String>,
    /// (name, rate, buffer frames); 0 = automatic
    pub devices: Vec<(String, u32, u32)>,
}

impl DevicePrefs {
    pub fn load() -> Self {
        let mut prefs = DevicePrefs::default();
        let Ok(text) = std::fs::read_to_string(FILE) else { return prefs };
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.as_slice() {
                ["pinned", name] if !name.is_empty() => prefs.pinned = Some(name.to_string()),
                ["device", name, rate, buffer] => {
                    prefs.devices.push((name.to_string(), rate.parse().unwrap_or(0), buffer.parse().unwrap_or(0)));
                }
                _ => {}
            }
        }
        prefs
    }

    pub fn save(&self) {
        let mut text = String::new();
        if let Some(name) = &self.pinned {
            text.push_str(&format!("pinned\t{name}\n"));
        }
        for (name, rate, buffer) in &self.devices {
            text.push_str(&format!("device\t{name}\t{rate}\t{buffer}\n"));
        }
        let _ = std::fs::write(FILE, text);
    }

    /// The rate and buffer this output was last used with: (0, 0) when it is new.
    pub fn settings(&self, name: &str) -> (u32, u32) {
        self.devices.iter().find(|d| d.0 == name).map_or((0, 0), |d| (d.1, d.2))
    }

    pub fn remember(&mut self, name: &str, rate: u32, buffer: u32) {
        match self.devices.iter_mut().find(|d| d.0 == name) {
            Some(d) => { d.1 = rate; d.2 = buffer; }
            None => self.devices.push((name.to_string(), rate, buffer)),
        }
    }
}

/// A short name for the bar: "Динамики (Razer BlackShark V2 X USB)" -> "Razer BlackShark V2 X USB".
pub fn short_name(name: &str) -> String {
    let inner = name.split_once('(').and_then(|(_, rest)| rest.rsplit_once(')').map(|(inner, _)| inner.trim()));
    let base = inner.filter(|inner| !inner.is_empty()).unwrap_or(name);
    base.strip_prefix(crate::audio_engine::device::ASIO_PREFIX).unwrap_or(base).to_string()
}
