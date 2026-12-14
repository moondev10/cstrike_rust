//! What every hook may use of the engine.

use std::cell::RefCell;

use gs_console::cvar::Cvars;
use gs_draw::localize::Localize;
use gs_fs::FileSystem;
use winit::window::Window;

/// The engine as a hook sees it: the window and the GPU, the game's files, the screen, the
/// console's variables, the original's text, and console text to run.
pub struct Host<'a> {
    pub window: &'a Window,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    /// The frames' format (the window's surface).
    pub format: wgpu::TextureFormat,
    pub fs: &'a FileSystem,
    /// The screen: the video mode's pixels, which the engine, the HUD and the views draw at.
    pub size: (u32, u32),
    pub cvars: &'a Cvars,
    /// The original's text (`#Cstrike_…` tokens).
    pub localize: &'a Localize,
    /// Console text the plugins queued ([`Host::command`]), which the engine runs before it
    /// next runs the console.
    pub commands: &'a RefCell<Vec<String>>,
}

impl Host<'_> {
    /// A cvar's value (0 when there is none).
    pub fn cvar(&self, name: &str) -> f32 {
        self.cvars.value(name)
    }

    /// Queues console text (a command, `name value`), run as if typed.
    pub fn command(&self, text: &str) {
        self.commands.borrow_mut().push(format!("{text}\n"));
    }

    /// The text a `#token` stands for, else the string itself.
    pub fn localize(&self, token: &str) -> String {
        self.localize.text(token).to_owned()
    }
}
