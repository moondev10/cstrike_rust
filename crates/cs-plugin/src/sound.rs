//! Sound for plugins: every sound the engine starts, which a plugin may play its own way in its
//! place, the listener of each frame, and a stream of its own the device mixes in.

/// Where a sound the engine starts comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundFrom {
    /// `svc_sound`.
    Server,
    /// `svc_spawnstaticsound`.
    Static,
    /// Client code: events (`EV_PlaySound`), temp entities, `pfnPlaySoundByIndex`.
    Client,
    /// The local player's predicted movement (`PM_PlaySound`: steps, jumps, landings).
    Movement,
    /// The view model's sound event (studio event 5004 on the view model).
    ViewModel,
    /// Another model's sound event (studio event 5004).
    Model,
    /// The HUD (`pfnPlaySoundByName`), on the view entity.
    Hud,
}

/// A sound the engine is about to start, change or stop.
#[derive(Debug, Clone, Copy)]
pub struct SoundCue<'a> {
    /// The sample as the engine names it (`weapons/ak47-1.wav`, `!HG_ALERT0`).
    pub sample: &'a str,
    pub entity: i32,
    pub channel: i32,
    pub origin: [f32; 3],
    pub volume: f32,
    pub attenuation: f32,
    pub pitch: i32,
    /// `SND_*`: a stop or a change of a playing sound when `SND_STOP` / `SND_CHANGE_*` is set.
    pub flags: i32,
    pub from: SoundFrom,
}

/// The listener of a frame's sound update (`S_Update`).
pub struct SoundFrame<'a> {
    /// The view's origin and axes (`r_origin`, `vpn`, `vright`, `vup`).
    pub origin: [f32; 3],
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// `cl.viewentity`: sounds on it are the player's own.
    pub view_entity: i32,
    /// The latest packet's entity origins by index (brush models at their centre).
    pub entity_origins: &'a [Option<[f32; 3]>],
    /// `cl.time`.
    pub time: f64,
    pub paused: bool,
    /// The view is under water.
    pub underwater: bool,
    /// A cvar's value.
    pub cvar: &'a dyn Fn(&str) -> f32,
    /// How far a line from the first point to the second gets through the world (0–1).
    pub trace: &'a dyn Fn([f32; 3], [f32; 3]) -> f32,
}

/// A plugin's side of the sound system, which the engine's audio owns once the device opens.
pub trait PluginSounds {
    /// A sound the engine is about to start, change or stop; whether the plugin plays it its
    /// own way (the engine then leaves it out).
    fn cue(&mut self, cue: &SoundCue) -> bool;

    /// `svc_stopsound`: the sound on `entity`'s `channel` stops.
    fn stop(&mut self, _entity: i32, _channel: i32) {}

    /// `S_StopAllSounds`.
    fn stop_all(&mut self) {}

    /// The frame's listener, after the frame's sounds started.
    fn update(&mut self, frame: &SoundFrame);
}

/// A plugin's sounds: what hears the engine's, and the stream it plays its own on.
pub struct PluginAudio {
    pub sounds: Box<dyn PluginSounds>,
    pub stream: Box<dyn gs_sound::device::Stream>,
}
