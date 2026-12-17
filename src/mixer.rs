//! Mixer model: one channel per instrument + master handled in Project.
use serde::{Deserialize, Serialize};

pub const NUM_CH: usize = 10;
/// Extra mixer channels that channel-rack sounds and arrangement tracks can be routed to.
pub const NUM_INSERTS: usize = 16;
/// Every mixer strip: the instrument channels followed by the inserts.
pub const NUM_STRIPS: usize = NUM_CH + NUM_INSERTS;
pub const CH_NAMES: [&str; NUM_CH] = ["Kick", "Snare", "Clap", "Hi-Hat", "Perc", "Synth", "808 Bass", "Wavetable", "Analog", "Audio"];
pub const CH_SYNTH: usize = 5;
pub const CH_BASS: usize = 6;
pub const CH_WT: usize = 7;
pub const CH_AN: usize = 8;
pub const CH_AUDIO: usize = 9;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub name: String,
    pub volume: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    pub delay_send: f32,
    /// Instrument channels: `Some(i)` sends the channel into insert `i` instead of straight to the master.
    #[serde(default)]
    pub output: Option<usize>,
}

/// What an insert is in the node mixer: not in use, a channel tracks play into, or a bus channels play into.
pub const ROLE_FREE: u8 = 0;
pub const ROLE_CHANNEL: u8 = 1;
pub const ROLE_BUS: u8 = 2;

/// Where insert `i` sends its sound: `Some(bus)` into another insert that itself goes to the master, else the master.
/// One floor only, so the engine never has to sort a chain of buses.
pub fn insert_target(ch: &[Channel], i: usize) -> Option<usize> {
    let to = ch.get(NUM_CH + i)?.output?;
    (to != i && to < NUM_INSERTS && ch.get(NUM_CH + to).is_some_and(|bus| bus.output.is_none())).then_some(to)
}

/// Name of a routing target for menus: "Master" or "Insert N".
pub fn output_label(o: Option<usize>) -> String {
    match o {
        None => "Master".to_string(),
        Some(i) => format!("Insert {}", i + 1),
    }
}

pub fn default_channels() -> Vec<Channel> {
    let vols = [0.95, 0.8, 0.7, 0.55, 0.6, 0.7, 0.9, 0.7, 0.7, 0.85];
    (0..NUM_STRIPS)
        .map(|i| Channel {
            name: if i < NUM_CH { CH_NAMES[i].to_string() } else { format!("Insert {}", i - NUM_CH + 1) },
            volume: if i < NUM_CH { vols[i] } else { 0.85 },
            pan: match i {
                3 => 0.15,
                4 => -0.2,
                _ => 0.0,
            },
            mute: false,
            solo: false,
            delay_send: if i == CH_SYNTH || i == CH_WT || i == CH_AN { 0.22 } else { 0.0 },
            output: None,
        })
        .collect()
}

/// Effective gain of each strip after mute/solo. Solo works inside a group: instrument channels
/// among themselves, inserts among themselves.
pub fn effective_gains(ch: &[Channel]) -> [f32; NUM_STRIPS] {
    let solo_src = ch.iter().take(NUM_CH).any(|c| c.solo);
    let solo_ins = ch.iter().skip(NUM_CH).take(NUM_INSERTS).any(|c| c.solo);
    // a soloed channel keeps the bus it plays into, a soloed bus keeps the channels that play into it
    let soloed = |i: usize| ch.get(NUM_CH + i).is_some_and(|c| c.solo);
    let kept = |i: usize| soloed(i)
        || insert_target(ch, i).is_some_and(soloed)
        || (0..NUM_INSERTS).any(|k| soloed(k) && insert_target(ch, k) == Some(i));
    let mut g = [0.0; NUM_STRIPS];
    for (i, c) in ch.iter().enumerate().take(NUM_STRIPS) {
        let (any_solo, keep) = if i < NUM_CH { (solo_src, c.solo) } else { (solo_ins, kept(i - NUM_CH)) };
        g[i] = if c.mute || (any_solo && !keep) { 0.0 } else { c.volume };
    }
    g
}
