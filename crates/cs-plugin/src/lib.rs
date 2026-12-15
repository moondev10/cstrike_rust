//! The game's plugin interface (not in the original; docs/deviations.md "Plugins"). A plugin is
//! built into the game and hooks it where the game asks: nothing of the original changes unless
//! a plugin says so, and the game and the client know no plugin by name. Every hook that runs
//! with the game going gets the engine as one [`Host`] (window, GPU, files, screen, cvars, the
//! original's text, console text to run). The hooks:
//!
//! - setup: the backends a plugin can draw on, linear-light blending of the 2D overlay
//!   ([`Plugin::video_needs`]), its console commands and cvars, files read in place of the
//!   game's, font faces the schemes may name, a skin for the game UI's panels, its start once
//!   the renderer is made, each level's geometry and textures as it loads, the game's end;
//! - each host frame, after the client's packets: the game's connection ([`ClientFrame`]);
//! - the console: every command before the engine handles it;
//! - the HUD ([`cs_client::hud::HudEngine`]'s extension hooks): elements drawn in place of the
//!   original's, the user messages, the chat's lines, input on a replaced menu, the crosshair;
//!   the engine's net graph, which a plugin may draw its own way ([`NetGraphView`]);
//! - rendering ([`RenderFrame`]): the world's surfaces, the view model and the player models a
//!   plugin draws its own way (the engine leaves them out), and draws of its own at the stages
//!   of the frame's pass; then an overlay over the finished frame;
//! - input ([`InputContext`]): every window event before the engine reads it, with the cursor
//!   and the chat line being typed (which a plugin may edit its own way);
//! - the game UI ([`GameMenu`]): a main menu and pause menu of its own in place of GameUI's,
//!   under GameUI's dialogs, running the game menu's commands;
//! - sound: every sound the engine starts, which a plugin may play its own way in its place,
//!   the listener of each frame, and a stream of its own the device mixes in.

mod host;
mod input;
mod render;
mod sound;

use std::net::SocketAddrV4;

use cs_client::hud::{ChatPrint, Hud, HudElement, HudEngine, HudLayer, MenuAction, MenuInput};
use gs_assets::{MapAssets, RgbaImage};
use gs_console::cvar::Cvars;
use gs_console::{Args, Console};
use gs_draw::Screen;
use gs_fs::FileSystem;
use gs_protocol::messages::Resource;
use gs_render::Renderer;
use winit::event::WindowEvent;

pub use cs_client::weapons::WeaponAction;
pub use gs_gameui::plugin_panels::{
    PanelButton, PanelField, PanelSection, PausePanel, command as panel_command,
    same_shape as panels_same_shape,
};
pub use gs_render::{LayerDraw, Stage};
pub use host::Host;
pub use input::{ChatEdit, InputContext};
pub use render::{
    Aim, Bleed, Claims, Detonation, Flash, Grenade, Impact, PlayerModel, RenderFrame, Scope, Smoke,
    StudioProp, ViewModel, ViewMotion, WorldFlash,
};
pub use sound::{PluginAudio, PluginSounds, SoundCue, SoundFrame, SoundFrom};

/// What a plugin needs of the video setup, asked before the device is made.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoNeeds {
    /// Backends it cannot draw on: the player's choice of one is passed over.
    pub unsupported: Vec<wgpu::Backend>,
    /// The backends to try first when the player chose none it can draw on.
    pub preferred: Vec<wgpu::Backend>,
    /// Its 2D images blend in linear light ([`gs_draw::Screen::draw_linear`]), where the
    /// adapter can.
    pub linear_blending: bool,
    /// It draws the view in high range at its own samples and resolves it
    /// ([`RenderFrame::draw_in_high_range`]): the engine's 4× multisampled target, which would
    /// then take only that resolve and the 2D drawn over it, is left out (a quarter of the
    /// bandwidth for those on a weak GPU, the same picture).
    pub own_multisampling: bool,
}

/// What the engine knows for a plugin's HUD besides the client HUD and the [`Host`].
pub struct HudInputs<'a> {
    /// The local player's weapon bits (the client data's).
    pub weapons: u32,
    /// The weapon the local player holds as client weapon prediction leaves it after their
    /// newest command (`m_iId`): a switch shows the frame it is chosen, before the HUD's
    /// `CurWeapon`. `None` before a prediction or without `m_iId` (`cl_lw 0`).
    pub weapon: Option<i32>,
    /// The name of the key bound to a command (`rebuy`), empty without one.
    pub key_for: &'a dyn Fn(&str) -> String,
    /// The message mode: to the team, and what is typed.
    pub chat: Option<(bool, String)>,
    /// The connected game server.
    pub server: Option<SocketAddrV4>,
    /// The local player's team (1 Terrorist, 2 CT, 0 unknown/spectator).
    pub team: i32,
    /// Whether the HUD has a live player in this entity slot.
    pub alive: &'a dyn Fn(usize) -> bool,
    /// The players (entities) the plugins run ([`Plugin::own_players`]).
    pub ours: &'a [usize],
}

/// The game's own connection as a host frame leaves it ([`Plugin::frame`]).
pub struct ClientFrame<'a> {
    /// `realtime` and `host_frametime` (seconds).
    pub realtime: f64,
    pub frametime: f64,
    /// The game server the client is connected to (signing on or in the game).
    pub server: Option<SocketAddrV4>,
    /// The client's settings as this frame's cvars left them (`CL_Move`'s, the connection's,
    /// the netchan's; the userinfo), and `ex_interp` (seconds).
    pub config: &'a gs_client::ClientConfig,
    pub ex_interp: f64,
    /// The client's answer to a server's query of a cvar (`svc_sendcvarvalue`).
    pub cvar_reply: &'a dyn Fn(&str) -> String,
    /// The local player as the newest prediction leaves them, while in the game and not
    /// spectating.
    pub player: Option<PlayerMove>,
    /// Player entity `n` as the client has them, while the newest packet does
    /// ([`gs_client::Client::player_in_view`]).
    pub seen: &'a dyn Fn(usize) -> Option<PlayerSeen>,
}

/// The local player as the newest prediction leaves them, for a plugin to drive
/// ([`Plugin::drive`], [`Plugin::steer`]): the frame's time, the level, where they are and how
/// fast, where they look, on the ground, ducked, in water or on a ladder, how fast their weapon
/// lets them run, the `sv_airaccelerate` they move with, how many of their commands the server
/// has not acknowledged yet (the newest part of the prediction is the client's own guess), the
/// jump stamina they have left (CS's `fuser2`, ms), the server's address (none: no connection,
/// a demo played); whether a box (`usehull`: 0 standing, 1 ducked, 2 a point) goes from one
/// place to another through the world and its solid entities.
#[derive(Clone, Copy)]
pub struct DriveIn<'a> {
    pub realtime: f64,
    pub frametime: f64,
    pub map: &'a str,
    pub origin: [f32; 3],
    pub velocity: [f32; 3],
    pub angles: [f32; 3],
    pub on_ground: bool,
    pub ducked: bool,
    pub free: bool,
    pub maxspeed: f32,
    pub airaccelerate: f32,
    pub in_flight: u32,
    pub stamina: f32,
    pub server: Option<SocketAddrV4>,
    pub clear: &'a dyn Fn([f32; 3], [f32; 3], i32) -> bool,
}

/// A plugin driving the local player this frame: the view, and the command made now (none:
/// no command this frame).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drive {
    pub angles: [f32; 3],
    pub command: Option<DriveCommand>,
}

/// A command a plugin makes for the local player: its moves, buttons, and the seconds it
/// covers (its `msec`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DriveCommand {
    pub forwardmove: f32,
    pub sidemove: f32,
    pub buttons: u16,
    pub seconds: f64,
}

/// Another player as the client sees them ([`ClientFrame::seen`]): when the packet came, where
/// they are, where they look (pitch, yaw), ducked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSeen {
    pub time: f64,
    pub origin: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub ducked: bool,
}

impl PlayerSeen {
    /// A player entity as the client has it: where it is drawn, its view (the state's pitch is
    /// the view's over −3, as the client keeps a player's).
    pub fn of(e: &gs_client::ClEntity) -> PlayerSeen {
        let angles = e.curstate.angles();
        PlayerSeen {
            time: f64::from(e.curstate.msg_time()),
            origin: e.origin,
            pitch: angles[0] * -3.0,
            yaw: angles[1],
            ducked: e.curstate.usehull() == 1,
        }
    }
}

/// The local player's movement in a frame ([`ClientFrame::player`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerMove {
    /// Their entity on the server (`playernum + 1`).
    pub entity: usize,
    /// Where they are and how fast they move (the predicted `origin`, `velocity`).
    pub origin: [f32; 3],
    pub velocity: [f32; 3],
    /// The view's angles, and this frame's command's buttons (`IN_*`) and moves.
    pub angles: [f32; 3],
    pub buttons: u16,
    pub forwardmove: f32,
    pub sidemove: f32,
    /// On the ground; ducked (the duck hull).
    pub on_ground: bool,
    pub ducked: bool,
}

/// A plugin's scene behind the main menu ([`Plugin::menu_scene`]): its view and its draws, each
/// at its stage, with their high-range resolve when it draws them so.
pub struct MenuScene {
    pub view: gs_render::View,
    pub layers: Vec<(Stage, std::sync::Arc<dyn LayerDraw>)>,
    pub hdr: Option<std::sync::Arc<dyn gs_render::HdrResolve>>,
}

/// GameUI as a plugin's game menu sees it ([`Plugin::game_menu`]).
pub struct GameMenu<'a> {
    /// A level is loaded: the pause menu, else the main menu.
    pub in_game: bool,
    /// A GameUI dialog shows (the options, the server browser, the console, a message box): it
    /// has the mouse and the keys.
    pub dialog: bool,
    /// Game menu commands the plugin runs, as GameUI's menu items run them
    /// (`OpenCreateMultiplayerGameDialog`, `ResumeGame`, `Disconnect`, `Quit`).
    pub commands: Vec<String>,
    /// What a key number is bound to (`Key_BindingForKey`, "" unbound), for its settings.
    pub binding: &'a dyn Fn(u8) -> String,
    /// The video modes and backends its settings offer (GameUI's `IGameUIFuncs` view); a change
    /// runs as the original's video options run it (`_setvideomode`, `_setrenderer`,
    /// `_restart`).
    pub video: &'a VideoSettings,
    /// A level loading: the loading dialog's progress, which the plugin may show its own way.
    pub loading: Option<&'a Loading>,
    /// The plugin shows its loading screen: GameUI's loading dialog then does not paint (it
    /// paints again for an error).
    pub loading_shown: bool,
    /// The plugins' panels on the pause menu ([`Plugin::pause_panels`]); GameUI draws them
    /// under its own pause menu where no plugin shows its game menu.
    pub panels: Vec<PausePanel>,
}

/// A level loading as GameUI's loading dialog shows it ([`GameMenu::loading`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loading {
    /// The level's map (`de_dust2`), empty until the server names it.
    pub map: String,
    /// The progress bar's fraction and the status line.
    pub fraction: f32,
    pub status: String,
    /// The secondary bar's fraction and line, while it shows (a download).
    pub secondary: Option<(f32, String)>,
}

/// The video setup as the game UI's options see it ([`GameMenu::video`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoSettings {
    /// The modes (width, height) and the one running.
    pub modes: Vec<(i32, i32)>,
    pub mode: (i32, i32),
    pub windowed: bool,
    /// The running backend's settings name (`dx12`), and every one offered with its label.
    pub renderer: String,
    pub renderers: Vec<(String, String)>,
}

/// What the engine's net graph (`SCR_NetGraph`) reads, for a plugin drawing it.
pub struct NetGraphView<'a> {
    /// The client's frame and command rings, sequences, flow rates and interpolation.
    pub stats: &'a gs_client::NetStats<'a>,
    /// `+graph` is held.
    pub graph_held: bool,
    /// `host_frametime` and `realtime`, seconds.
    pub frametime: f64,
    pub realtime: f64,
    pub link: NetLink,
}

/// What the client is connected to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetLink {
    /// A demo plays.
    Demo,
    /// Connected, not yet in the game.
    Loading,
    /// In the game on a server.
    Online,
}

/// An image a plugin has the world drawn with in place of the level's own
/// ([`Plugin::world_images`]), of any size, in the image's own colours (before the gamma).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorldImage {
    /// The level's `index`th texture ([`MapAssets::textures`]): a clear texel alpha 0, the rest
    /// 255; with its relief when the plugin made one, for one lighting the world per texel (the
    /// engine does not): per texel the unit normal, X right and Y down the texture, each
    /// `·0.5 + 0.5` as a byte (RGB), of the image's size.
    Texture { index: usize, image: RgbaImage, relief: Option<RgbaImage> },
    /// The sky's six faces (`rt bk lf ft up dn`, [`gs_assets::SkyBox::faces`]), all of one size.
    Sky(Box<[RgbaImage; 6]>),
}

/// What of the engine's drawing a plugin can do its own way ([`Plugin::takes`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    /// The muzzle flashes of the view model it stands in for: the engine leaves out its
    /// sprites (events 5001–5031), and [`ViewModel::flashes`] says which of its attachments
    /// flashed each frame.
    ViewModelFlashes,
    /// The shells of the view model it stands in for: the engine spawns none of the local
    /// player's, and [`ViewModel::shells`] counts them each frame.
    ViewModelShells,
    /// The map's weather ([`RenderFrame::weather`] says what the map has): the engine spawns
    /// no raindrops or snowflakes.
    Weather,
    /// The muzzle flashes of the world's models (the players' guns): the engine leaves out
    /// their sprites, and [`RenderFrame::flashes`] lists them.
    WorldFlashes,
    /// Grenades' detonations and the bomb's: [`RenderFrame::detonations`] lists them (a
    /// flashbang's; an HE grenade's or the bomb's it took, [`Plugin::explosion`]).
    GrenadeExplosions,
    /// A flashbang's blinding of the view ([`RenderFrame::flash`]): the engine leaves out its
    /// white fade.
    ScreenFlash,
    /// The decals of the bullets' impacts on the world: the engine leaves out their decals,
    /// and [`RenderFrame::impacts`] lists the impacts.
    ImpactDecals,
    /// The smoke grenades' smokes: the engine makes no gas cloud of their detonations, and
    /// [`RenderFrame::smokes`] lists them.
    GrenadeSmokes,
    /// The blood of hits: the engine draws none of its blood sprites and streams, nor, while
    /// the plugin places the world's decals ([`Takeover::ImpactDecals`]), the blood decals;
    /// [`RenderFrame::bleeds`] lists the hits.
    Blood,
    /// Something of the player the view looks out of (their legs, their shadow), whom the
    /// engine does not draw: the engine poses their model and the gun in their hands all the
    /// same and shows them in [`RenderFrame::players`] and its props, marked unseen.
    UnseenBody,
}

/// An extension built into the game. Every hook defaults to leaving the original as it is.
pub trait Plugin {
    /// Its name, for the log.
    fn name(&self) -> &'static str;

    /// What it needs of the video setup.
    fn video_needs(&self) -> VideoNeeds {
        VideoNeeds::default()
    }

    /// Adds its commands and cvars to the console.
    fn register(&self, _console: &mut Console) {}

    /// Files the engine reads in place of the game's (`(game path, bytes)`: a scheme, images),
    /// asked once before the screen and the game UI are made.
    fn game_files(&mut self, _fs: &FileSystem) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }

    /// TrueType faces (a file's bytes each) the schemes may name besides the installed fonts.
    fn fonts(&mut self) -> Vec<Vec<u8>> {
        Vec::new()
    }

    /// A skin for the game UI's panels ([`gs_vgui::skin`]): their look drawn in place of their
    /// own (the first plugin's).
    fn vgui_skin(&mut self) -> Option<Box<dyn gs_vgui::skin::Skin>> {
        None
    }

    /// Starts it, once the renderer is made (whose formats and samples the frame's pass has).
    fn start(&mut self, _host: &Host, _renderer: &Renderer) {}

    /// A level loaded: its geometry and textures, and the renderer that loaded it (its
    /// [`Renderer::world_surfaces`]), for a plugin that draws the world its own way.
    fn level(&mut self, _host: &Host, _map: &MapAssets, _renderer: &Renderer) {}

    /// Each host frame, after the client sent its command and read the server's packets.
    fn frame(&mut self, _host: &Host, _client: &ClientFrame) {}

    /// The world's images it draws its own way from now on, since the last call (once a host
    /// frame).
    fn world_images(&mut self, _cvars: &Cvars) -> Vec<WorldImage> {
        Vec::new()
    }

    /// The world's images a plugin's [`Plugin::world_images`] gave this frame, which the game
    /// draws now: for one drawing the world its own way.
    fn world_images_shown(&mut self, _host: &Host, _images: &[WorldImage]) {}

    /// The game quits (`Host_Shutdown`, after the client disconnected).
    fn shutdown(&mut self) {}

    /// A console command, before the engine handles it — the player's that would go to the
    /// server too (`say`) — whether the plugin took it (it goes no further).
    fn command(&mut self, _args: &Args) -> bool {
        false
    }

    /// Text the server has the client run (`svc_stufftext`), before it is checked and queued:
    /// what is run in its place (`None`: as it is; empty: nothing). `entered`: seconds since
    /// the client entered the level's game, `None` while it still connects or loads.
    fn server_text(
        &mut self,
        _cvars: &Cvars,
        _text: &str,
        _entered: Option<f32>,
    ) -> Option<String> {
        None
    }

    /// It draws its own `element` in place of the original's ([`HudEngine::replaces`]).
    fn replaces(&self, _element: HudElement) -> bool {
        false
    }

    /// It leaves `element` out for now ([`HudEngine::suppresses`]).
    fn suppresses(&self, _element: HudElement) -> bool {
        false
    }

    /// Where the engine's MOTD browser shows its page (screen pixels) over the plugin's own
    /// text window ([`HudElement::TextWindow`]), while it shows the MOTD.
    fn motd_page_rect(&self) -> Option<(i32, i32, i32, i32)> {
        None
    }

    /// A user message as the server sent it, before the HUD reads it
    /// ([`HudEngine::user_message`]).
    fn user_message(&mut self, _hud: &Hud, _eng: &dyn HudEngine, _name: &str, _data: &[u8]) {}

    /// A chat line the client printed ([`HudEngine::chat_line`]).
    fn chat_line(&mut self, _print: &ChatPrint) {}

    /// Input on a menu it draws in place of the original's ([`HudEngine::menu_input`]); the
    /// commands it sends go to [`Host::command`]. What the menu does.
    fn menu_input(&mut self, _host: &Host, _element: HudElement, _input: &MenuInput) -> MenuAction {
        MenuAction::Stay
    }

    /// The HUD is about to draw (at the first of [`HudEngine::draw_extensions`]' layers in a
    /// frame): what it shows, read from the client HUD and the engine.
    fn update_hud(&mut self, _host: &Host, _hud: &Hud, _eng: &dyn HudEngine, _inputs: &HudInputs) {}

    /// Draws its HUD elements at `layer` among the original's, after [`Plugin::update_hud`].
    fn draw_hud(&mut self, _renderer: &mut Renderer, _screen: &mut Screen, _layer: HudLayer) {}

    /// The boxes (`x y w h`, screen pixels) of the HUD elements it draws in place of the
    /// original's that the original's status bar keeps clear of ([`HudEngine::place_text`]).
    fn hud_boxes(&self) -> Vec<[i32; 4]> {
        Vec::new()
    }

    /// Draws the crosshair it replaces ([`HudEngine::draw_crosshair`]) on `screen`, after the
    /// frame's [`Plugin::render`].
    fn draw_crosshair(&mut self, _renderer: &mut Renderer, _screen: &mut Screen, _cvars: &Cvars) {}

    /// Each frame the game UI shows: whether the plugin shows its own main menu (the pause menu
    /// in a level) in place of GameUI's game menu and background, which GameUI then leaves out;
    /// its commands go in `menu`.
    fn game_menu(&mut self, _host: &Host, _menu: &mut GameMenu<'_>) -> bool {
        false
    }

    /// Draws its game menu, after [`Plugin::game_menu`] said it shows: under GameUI's dialogs.
    fn draw_game_menu(&mut self, _renderer: &mut Renderer, _screen: &mut Screen) {}

    /// The players (entities) it runs on the player's server, which the HUD marks.
    fn own_players(&self) -> Vec<usize> {
        Vec::new()
    }

    /// Where its own player `entity` is drawn instead of where the packets interpolate them (a
    /// moment back): where its client has them now; none leaves them as the engine has them.
    fn shown_at(&self, _entity: usize) -> Option<[f32; 3]> {
        None
    }

    /// In-memory custom resources to declare to the server and upload on request.
    fn custom_resources(&mut self) -> Vec<(Resource, Vec<u8>)> {
        Vec::new()
    }

    /// The connect packet's authenticator, wrapped in one of its own (the client's is `inner`):
    /// a plugin may give its own ticket. `inner` as it is by default.
    fn wrap_authenticator(&mut self, inner: Box<dyn gs_client::auth::Authenticator>) -> Box<dyn gs_client::auth::Authenticator> {
        inner
    }

    /// The local player's command this frame taken over (a run played for them), after the
    /// player's own input made it and before it is sent; none leaves it the player's.
    fn drive(&mut self, _host: &Host, _player: &DriveIn) -> Option<Drive> {
        None
    }

    /// The yaw the local player's own command `own` (none taken over: [`Plugin::drive`]) goes
    /// out with in place of their view's (a strafe helper's: the view stays theirs); none
    /// leaves it.
    fn steer(&mut self, _host: &Host, _player: &DriveIn, _own: &DriveCommand) -> Option<f32> {
        None
    }

    /// Adjust the local player's own command before it is sent, preserving the original input
    /// unless fields are explicitly changed. Called for every plugin when no `drive` took over.
    fn adjust_move(&mut self, _host: &Host, _player: &DriveIn, _own: &mut DriveCommand) {}

    /// How many user commands the client holds back before sending them in one packet (a
    /// `fakelag`): `0` sends them as `cl_cmdrate` and the channel's rate allow. The client
    /// holds back at most what one `clc_move` carries.
    fn choke(&mut self, _cvars: &Cvars) -> u32 {
        0
    }

    /// Whether this plugin explicitly sends zero-duration user commands (an `airstuck`).
    /// Ordinary zeroes produced by high frame rates remain unsent.
    fn zero_msec(&mut self, _cvars: &Cvars) -> bool {
        false
    }

    /// Override for the number of new user commands in the next `clc_move`; `None` keeps the
    /// client's normal sequence-based count. Backups and the outgoing sequence are unchanged.
    fn move_new_commands(&mut self, _cvars: &Cvars) -> Option<usize> {
        None
    }

    /// Target sequence for the next movement command, selected from its normal sequence and
    /// buttons; `None` leaves transport unchanged. The client applies it only to a ready move.
    fn move_sequence(&mut self, _next_sequence: u32, _buttons: u16) -> Option<u32> {
        None
    }

    /// Called after the client actually transmits a movement packet, not when one is merely queued.
    fn move_sent(&mut self) {}

    /// Fake latency in seconds requested for the next movement packet; `None` acknowledges the
    /// latest server frame normally. The client chooses a frame alias from measured frame times.
    fn move_ack_latency(&mut self) -> Option<f64> {
        None
    }

    /// Server pause state changed (`svc_setpause`).
    fn pause(&mut self, _paused: bool) {}

    /// A player's voice as the server relays it (`svc_voicedata`: the talker's entity and their
    /// packet, in the codec's wire format), but the local player's own.
    fn voice_data(&mut self, _sender: usize, _data: &[u8]) {}

    /// Voice the plugin speaks this move in place of the microphone: a packet in the codec's
    /// wire format (`gs-voicecodec`'s) into `out`, its length; 0 leaves the microphone's.
    fn voice_out(&mut self, _out: &mut [u8]) -> usize {
        0
    }

    /// Its panels on the pause menu (the game menu's plugin shows them, else GameUI's pause
    /// menu: [`GameMenu::panels`]), none without any.
    fn pause_panels(&mut self, _cvars: &Cvars) -> Vec<PausePanel> {
        Vec::new()
    }

    /// The engine's net graph, each frame it would draw it (after the VGUI2 tree, while
    /// connected): whether the plugin drew its own (the engine's is then left out).
    fn net_graph(&mut self, _view: &NetGraphView, _cvars: &Cvars, _screen: &mut Screen) -> bool {
        false
    }

    /// The punch the view shows this frame (`V_CalcRefdef`'s `punchangle`), given the one the
    /// engine has (predicted or the server's) and the frame's time: only the view turns by it,
    /// whatever aims or is sent keeps the engine's.
    fn view_punch(&mut self, _cvars: &Cvars, punch: [f32; 3], _frametime: f32) -> [f32; 3] {
        punch
    }

    /// The model it draws in place of the engine's view model at `path`
    /// (`models/v_ak47.mdl`): `path` itself, or another whose sequences name the engine model's
    /// by index. `weapon` is the weapon held (`m_iId`) when the view model is the local
    /// player's own. The frame's view model goes to the first plugin that names one
    /// ([`RenderFrame::view_model`]).
    fn view_model_stand_in(&self, _path: &str, _weapon: Option<i32>) -> Option<String> {
        None
    }

    /// It does `what` of the engine's its own way: the engine leaves it out and tells of it in
    /// the frame ([`RenderFrame`]). Asked every frame: the answer may change.
    fn takes(&self, _what: Takeover) -> bool {
        false
    }

    /// It draws the explosion `d` (an HE grenade's, the bomb's) its own way (asked of a plugin
    /// that takes [`Takeover::GrenadeExplosions`]): the engine leaves out its explosion
    /// sprites, their lights and particles, its smoke puffs and its scorch (their sounds and
    /// the screen's shake stay).
    fn explosion(&self, _d: &Detonation) -> bool {
        false
    }

    /// The frame about to be drawn: what the plugin draws its own way it takes (the engine
    /// leaves it out), and its draws go in at the stages of the frame's pass.
    fn render(&mut self, _host: &Host, _frame: &mut RenderFrame) {}

    /// A scene drawn in place of the frame's (not in the original): behind the main menu while
    /// no level is loaded, whose main menu is over a picture, and over a level's while the
    /// plugin shows something over the whole screen (an item inspected). Asked for each frame
    /// with no level loaded or loading, after the frame's [`Plugin::game_menu`], and each
    /// level's frame after its [`Plugin::render`].
    fn menu_scene(&mut self, _host: &Host, _size: (u32, u32)) -> Option<MenuScene> {
        None
    }

    /// Draws over the finished frame: `target`, `size` pixels (the window's).
    fn overlay(&mut self, _host: &Host, _target: &wgpu::TextureView, _size: (u32, u32)) {}

    /// A window event, before the engine reads it; whether the plugin took it (the engine and
    /// the plugins after it see nothing of it).
    fn input(&mut self, _host: &Host, _event: &WindowEvent, _cx: &mut InputContext) -> bool {
        false
    }

    /// It takes the mouse (the cursor shows); `chat_open` while a chat line is being typed.
    fn wants_cursor(&self, _chat_open: bool) -> bool {
        false
    }

    /// Its sounds, asked once the audio device is open, for the device's `rate`.
    fn sounds(&mut self, _rate: u32) -> Option<PluginAudio> {
        None
    }
}

/// The plugins built into the game, each hook asked of them in order.
#[derive(Default)]
pub struct Plugins(Vec<Box<dyn Plugin>>);

impl Plugins {
    pub fn new(plugins: Vec<Box<dyn Plugin>>) -> Plugins {
        for p in &plugins {
            log::info!("plugin: {}", p.name());
        }
        Plugins(plugins)
    }

    /// What the plugins need of the video setup, together.
    pub fn video_needs(&self) -> VideoNeeds {
        let mut all = VideoNeeds::default();
        for needs in self.0.iter().map(|p| p.video_needs()) {
            all.unsupported.extend(needs.unsupported);
            all.preferred.extend(needs.preferred);
            all.linear_blending |= needs.linear_blending;
            all.own_multisampling |= needs.own_multisampling;
        }
        all.preferred.retain(|b| !all.unsupported.contains(b));
        all
    }

    pub fn register(&self, console: &mut Console) {
        for p in &self.0 {
            p.register(console);
        }
    }

    /// Every plugin's files, a later plugin's over an earlier's.
    pub fn game_files(&mut self, fs: &FileSystem) -> Vec<(String, Vec<u8>)> {
        self.0.iter_mut().flat_map(|p| p.game_files(fs)).collect()
    }

    pub fn fonts(&mut self) -> Vec<Vec<u8>> {
        self.0.iter_mut().flat_map(|p| p.fonts()).collect()
    }

    /// The first plugin's skin for the game UI.
    pub fn vgui_skin(&mut self) -> Option<Box<dyn gs_vgui::skin::Skin>> {
        self.0.iter_mut().find_map(|p| p.vgui_skin())
    }

    pub fn start(&mut self, host: &Host, renderer: &Renderer) {
        for p in &mut self.0 {
            p.start(host, renderer);
        }
    }

    pub fn level(&mut self, host: &Host, map: &MapAssets, renderer: &Renderer) {
        for p in &mut self.0 {
            p.level(host, map, renderer);
        }
    }

    pub fn frame(&mut self, host: &Host, client: &ClientFrame) {
        for p in &mut self.0 {
            p.frame(host, client);
        }
    }

    /// Every plugin's [`Plugin::world_images`], a later plugin's after an earlier's.
    pub fn world_images(&mut self, cvars: &Cvars) -> Vec<WorldImage> {
        self.0.iter_mut().flat_map(|p| p.world_images(cvars)).collect()
    }

    pub fn world_images_shown(&mut self, host: &Host, images: &[WorldImage]) {
        for p in &mut self.0 {
            p.world_images_shown(host, images);
        }
    }

    pub fn shutdown(&mut self) {
        for p in &mut self.0 {
            p.shutdown();
        }
    }

    /// Whether a plugin took the command.
    pub fn command(&mut self, args: &Args) -> bool {
        self.0.iter_mut().any(|p| p.command(args))
    }

    pub fn replaces(&self, element: HudElement) -> bool {
        self.0.iter().any(|p| p.replaces(element))
    }

    pub fn suppresses(&self, element: HudElement) -> bool {
        self.0.iter().any(|p| p.suppresses(element))
    }

    pub fn motd_page_rect(&self) -> Option<(i32, i32, i32, i32)> {
        self.0.iter().find_map(|p| p.motd_page_rect())
    }

    pub fn user_message(&mut self, hud: &Hud, eng: &dyn HudEngine, name: &str, data: &[u8]) {
        for p in &mut self.0 {
            p.user_message(hud, eng, name, data);
        }
    }

    pub fn chat_line(&mut self, print: &ChatPrint) {
        for p in &mut self.0 {
            p.chat_line(print);
        }
    }

    /// The server's text as the plugins leave it, each given what those before it left.
    pub fn server_text(&mut self, cvars: &Cvars, text: String, entered: Option<f32>) -> String {
        self.0.iter_mut().fold(text, |text, p| {
            p.server_text(cvars, &text, entered).unwrap_or(text)
        })
    }

    /// The input goes to the plugin that replaces `element`; what its menu does.
    pub fn menu_input(
        &mut self,
        host: &Host,
        element: HudElement,
        input: &MenuInput,
    ) -> MenuAction {
        self.0
            .iter_mut()
            .find(|p| p.replaces(element))
            .map_or(MenuAction::Stay, |p| p.menu_input(host, element, input))
    }

    pub fn update_hud(&mut self, host: &Host, hud: &Hud, eng: &dyn HudEngine, inputs: &HudInputs) {
        for p in &mut self.0 {
            p.update_hud(host, hud, eng, inputs);
        }
    }

    pub fn draw_hud(&mut self, renderer: &mut Renderer, screen: &mut Screen, layer: HudLayer) {
        for p in &mut self.0 {
            p.draw_hud(renderer, screen, layer);
        }
    }

    /// Where the original's status bar text block (`x y w h`) goes on a `screen_h`-high screen:
    /// clear of the plugins' HUD boxes ([`Plugin::hud_boxes`]), as [`clear_of`] moves it.
    pub fn place_text(&self, block: [i32; 4], screen_h: i32) -> [i32; 2] {
        let boxes: Vec<[i32; 4]> = self.0.iter().flat_map(|p| p.hud_boxes()).collect();
        [block[0], clear_of(block, &boxes, screen_h)]
    }

    /// The first plugin showing a game menu, with the plugins' panels: whether one does.
    pub fn game_menu(&mut self, host: &Host, menu: &mut GameMenu<'_>) -> bool {
        menu.panels = self
            .0
            .iter_mut()
            .flat_map(|p| p.pause_panels(host.cvars))
            .collect();
        self.0.iter_mut().any(|p| p.game_menu(host, menu))
    }

    pub fn draw_game_menu(&mut self, renderer: &mut Renderer, screen: &mut Screen) {
        for p in &mut self.0 {
            p.draw_game_menu(renderer, screen);
        }
    }

    pub fn draw_crosshair(&mut self, renderer: &mut Renderer, screen: &mut Screen, cvars: &Cvars) {
        if let Some(p) = self
            .0
            .iter_mut()
            .find(|p| p.replaces(HudElement::Crosshair))
        {
            p.draw_crosshair(renderer, screen, cvars);
        }
    }

    /// Whether a plugin drew the net graph (the first that does).
    pub fn net_graph(&mut self, view: &NetGraphView, cvars: &Cvars, screen: &mut Screen) -> bool {
        self.0.iter_mut().any(|p| p.net_graph(view, cvars, screen))
    }

    /// The punch the view shows: the engine's through every plugin's [`Plugin::view_punch`].
    pub fn view_punch(&mut self, cvars: &Cvars, punch: [f32; 3], frametime: f32) -> [f32; 3] {
        self.0
            .iter_mut()
            .fold(punch, |p, plugin| plugin.view_punch(cvars, p, frametime))
    }

    /// The first plugin's stand-in for the view model, and which plugin it is.
    pub fn view_model_stand_in(&self, path: &str, weapon: Option<i32>) -> Option<(usize, String)> {
        self.0
            .iter()
            .enumerate()
            .find_map(|(k, p)| p.view_model_stand_in(path, weapon).map(|model| (k, model)))
    }

    /// A plugin does `what` its own way.
    pub fn takes(&self, what: Takeover) -> bool {
        self.0.iter().any(|p| p.takes(what))
    }

    /// The plugin standing in for the view model at `path` does `what` of it its own way
    /// ([`Takeover::ViewModelFlashes`], [`Takeover::ViewModelShells`]).
    pub fn view_model_takes(&self, path: &str, weapon: Option<i32>, what: Takeover) -> bool {
        self.view_model_stand_in(path, weapon)
            .and_then(|(k, _)| self.0.get(k))
            .is_some_and(|p| p.takes(what))
    }

    /// A plugin draws the explosion `d` (an HE grenade's, the bomb's).
    pub fn explosion(&self, d: &Detonation) -> bool {
        self.0
            .iter()
            .any(|p| p.takes(Takeover::GrenadeExplosions) && p.explosion(d))
    }

    /// The scene behind the main menu, of the first plugin that draws one.
    pub fn menu_scene(&mut self, host: &Host, size: (u32, u32)) -> Option<MenuScene> {
        self.0.iter_mut().find_map(|p| p.menu_scene(host, size))
    }

    /// The frame to every plugin in turn.
    pub fn render(&mut self, host: &Host, frame: &mut RenderFrame) {
        for (k, p) in self.0.iter_mut().enumerate() {
            frame.plugin = k;
            p.render(host, frame);
        }
    }

    pub fn overlay(&mut self, host: &Host, target: &wgpu::TextureView, size: (u32, u32)) {
        for p in &mut self.0 {
            p.overlay(host, target, size);
        }
    }

    /// Whether a plugin took the event.
    pub fn input(&mut self, host: &Host, event: &WindowEvent, cx: &mut InputContext) -> bool {
        self.0.iter_mut().any(|p| p.input(host, event, cx))
    }

    pub fn own_players(&self) -> Vec<usize> {
        self.0.iter().flat_map(|p| p.own_players()).collect()
    }

    /// The first plugin's place to draw player `entity` at ([`Plugin::shown_at`]).
    pub fn shown_at(&self, entity: usize) -> Option<[f32; 3]> {
        self.0.iter().find_map(|p| p.shown_at(entity))
    }

    /// Custom resources supplied by all plugins for this connection frame.
    pub fn custom_resources(&mut self) -> Vec<(Resource, Vec<u8>)> {
        self.0
            .iter_mut()
            .flat_map(|p| p.custom_resources())
            .collect()
    }

    /// The first plugin's taking over the local player's command ([`Plugin::drive`]).
    pub fn drive(&mut self, host: &Host, player: &DriveIn) -> Option<Drive> {
        self.0.iter_mut().find_map(|p| p.drive(host, player))
    }

    /// Every plugin's adjustment to the local player's own command ([`Plugin::adjust_move`]).
    pub fn adjust_move(&mut self, host: &Host, player: &DriveIn, own: &mut DriveCommand) {
        for p in &mut self.0 {
            p.adjust_move(host, player, own);
        }
    }

    /// The first plugin's yaw for the local player's own command ([`Plugin::steer`]).
    pub fn steer(&mut self, host: &Host, player: &DriveIn, own: &DriveCommand) -> Option<f32> {
        self.0.iter_mut().find_map(|p| p.steer(host, player, own))
    }

    /// The commands the client holds back before sending: the most any plugin asks for
    /// ([`Plugin::choke`]).
    pub fn choke(&mut self, cvars: &Cvars) -> u32 {
        self.0.iter_mut().map(|p| p.choke(cvars)).max().unwrap_or(0)
    }

    /// The client's authenticator wrapped by each plugin in turn ([`Plugin::wrap_authenticator`]).
    pub fn wrap_authenticator(&mut self, inner: Box<dyn gs_client::auth::Authenticator>) -> Box<dyn gs_client::auth::Authenticator> {
        self.0.iter_mut().fold(inner, |auth, p| p.wrap_authenticator(auth))
    }

    /// Whether any plugin explicitly sends zero-duration commands ([`Plugin::zero_msec`]).
    pub fn zero_msec(&mut self, cvars: &Cvars) -> bool {
        self.0.iter_mut().any(|p| p.zero_msec(cvars))
    }

    /// The first plugin override for the next packet's new-command count.
    pub fn move_new_commands(&mut self, cvars: &Cvars) -> Option<usize> {
        self.0.iter_mut().find_map(|p| p.move_new_commands(cvars))
    }

    /// The first plugin's target for the next movement command's sequence.
    pub fn move_sequence(&mut self, next_sequence: u32, buttons: u16) -> Option<u32> {
        self.0.iter_mut().find_map(|p| p.move_sequence(next_sequence, buttons))
    }

    pub fn move_sent(&mut self) {
        for p in &mut self.0 {
            p.move_sent();
        }
    }

    /// The first plugin's fake latency for the next movement packet.
    pub fn move_ack_latency(&mut self) -> Option<f64> {
        self.0.iter_mut().find_map(|p| p.move_ack_latency())
    }

    pub fn pause(&mut self, paused: bool) {
        for p in &mut self.0 {
            p.pause(paused);
        }
    }

    pub fn voice_data(&mut self, sender: usize, data: &[u8]) {
        for p in &mut self.0 {
            p.voice_data(sender, data);
        }
    }

    /// The first plugin's voice this move ([`Plugin::voice_out`]).
    pub fn voice_out(&mut self, out: &mut [u8]) -> usize {
        self.0
            .iter_mut()
            .map(|p| p.voice_out(out))
            .find(|&n| n > 0)
            .unwrap_or(0)
    }

    pub fn wants_cursor(&self, chat_open: bool) -> bool {
        self.0.iter().any(|p| p.wants_cursor(chat_open))
    }

    /// Every plugin's sounds for a device at `rate`.
    pub fn sounds(&mut self, rate: u32) -> Vec<PluginAudio> {
        self.0.iter_mut().filter_map(|p| p.sounds(rate)).collect()
    }
}

/// `block`'s top (`x y w h`): where it was, else the nearest just above or below one of `boxes`
/// under or over it where it crosses none of them and stays on a `screen_h`-high screen; where it
/// was when there is no such place.
fn clear_of(block: [i32; 4], boxes: &[[i32; 4]], screen_h: i32) -> i32 {
    let [x, top, w, h] = block;
    let column: Vec<&[i32; 4]> = boxes
        .iter()
        .filter(|b| x < b[0] + b[2] && b[0] < x + w)
        .collect();
    let free = |y: i32| {
        y >= 0 && y + h <= screen_h && !column.iter().any(|b| y < b[1] + b[3] && b[1] < y + h)
    };
    std::iter::once(top)
        .chain(column.iter().flat_map(|b| [b[1] - h, b[1] + b[3]]))
        .filter(|&y| free(y))
        .min_by_key(|&y| (y - top).abs())
        .unwrap_or(top)
}

#[cfg(test)]
mod tests {
    use super::clear_of;

    #[test]
    fn message_text_moves_to_the_nearer_side_of_what_it_crosses() {
        // A radar at the top left: lines across its lower part go under it, on the screen.
        let radar = [0, 0, 300, 300];
        assert_eq!(clear_of([20, 220, 200, 100], &[radar], 1080), 300);
        // A bar at the bottom: lines over its top go above it.
        let bar = [600, 1000, 700, 80];
        assert_eq!(clear_of([700, 980, 300, 40], &[bar], 1080), 960);
        // Clear of both when the first move lands on another.
        assert_eq!(
            clear_of([20, 220, 200, 100], &[radar, [0, 300, 300, 50]], 1080),
            350
        );
        // Untouched where it crosses nothing.
        assert_eq!(clear_of([400, 220, 200, 100], &[radar, bar], 1080), 220);
    }
}
