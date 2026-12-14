//! The engine side of the HUD (docs/re/client-hud.md §2.3): [`HudEngine`] over the console,
//! the client, the renderer's sprite uploads and the 2D screen, plus the screen's VGUI2 scheme
//! and localization files.

use std::sync::Arc;

use cs_client::hud::{Avatar, HudEngine, HudTrace, PlayerInfo};
use gs_assets::RgbaImage;
use gs_client::Client;
use gs_common::info::InfoString;
use gs_console::Console;
use gs_draw::localize::Localize;
use gs_draw::scheme::Scheme;
use gs_draw::titles::{TextMessage, Titles};
use gs_draw::{Image, Screen, SprHandle, SpriteLoader};
use gs_formats::sprite::Sprite;
use gs_fs::FileSystem;
use gs_render::Renderer;
use gs_sound::chan;

use crate::audio::Audio;

/// Uploads HUD sprites and VGUI images through the renderer.
pub(crate) struct Loader<'a> {
    pub(crate) renderer: &'a mut Renderer,
    pub(crate) fs: &'a FileSystem,
}

impl SpriteLoader for Loader<'_> {
    fn load_sprite(&mut self, name: &str) -> Option<(Arc<Sprite>, u32)> {
        let data = self.fs.read(name).map_err(|e| log::debug!("HUD sprite {name}: {e}")).ok()?;
        let sprite = Arc::new(Sprite::parse(&data).map_err(|e| log::warn!("HUD sprite {name}: {e}")).ok()?);
        let texture = self.renderer.upload_overlay_sprite(name, &sprite);
        Some((sprite, texture))
    }

    fn load_image(&mut self, name: &str) -> Option<Image> {
        self.reload_image(name, None)
    }

    /// `DrawSetTextureFile`: `<name>.tga`, else `<name>.bmp` (`LoadBMP8`).
    fn reload_image(&mut self, name: &str, prev: Option<Image>) -> Option<Image> {
        let tga = format!("{name}.tga");
        let (path, w, h, pixels) = match RgbaImage::load(self.fs, &tga) {
            Ok(img) => (tga, img.width, img.height, img.pixels),
            Err(e) => {
                let bmp = format!("{name}.bmp");
                let data = self.fs.read(&bmp).map_err(|_| log::warn!("VGUI image {tga}: {e}")).ok()?;
                let (w, h, px) = load_bmp8(&data)?;
                (bmp, w, h, px)
            }
        };
        let texture = match prev {
            Some(p) => self.renderer.replace_overlay_image(p.texture, &path, w, h, &pixels),
            None => self.renderer.upload_overlay_image(&path, w, h, &pixels),
        };
        Some(Image { texture, width: w, height: h })
    }

    fn upload_rgba(&mut self, name: &str, width: u32, height: u32, rgba: &[u8]) -> Option<Image> {
        let texture = self.renderer.upload_overlay_image(name, width, height, rgba);
        Some(Image { texture, width, height })
    }
}

/// `LoadBMP8`: an 8-bit palettised BMP (palette right after a 40-byte info header, 256
/// entries), rows with Valve's stride arithmetic, bottom-up, alpha 255.
fn load_bmp8(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if data.len() < 14 || &data[..2] != b"BM" {
        return None;
    }
    let info = &data[14..];
    let rd = |o: usize| info.get(o..o + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (w, h) = (rd(4)?, rd(8)?);
    let (wu, hu) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    let pal = info.get(40..40 + 1024)?;
    let pixels = info.get(40 + 1024..)?;
    let stride = if w % 4 == 0 { w } else { w + (w + 4) % 4 } as usize;
    let mut out = vec![0u8; wu as usize * hu as usize * 4];
    for y in 0..hu as usize {
        let src = pixels.get((hu as usize - 1 - y) * stride..)?;
        for x in 0..wu as usize {
            let i = usize::from(*src.get(x)?) * 4;
            let o = (y * wu as usize + x) * 4;
            out[o..o + 4].copy_from_slice(&[pal[i + 2], pal[i + 1], pal[i], 255]);
        }
    }
    Some((wu, hu, out))
}

/// The 2D screen with the engine scheme (`TrackerScheme.res`), the client scheme
/// (`ClientScheme.res`) and the VGUI2 localization files (base game, GameUI, then the mod's),
/// at the game language.
pub fn new_screen(fs: &FileSystem) -> Screen {
    let scheme = |file: &str| {
        fs.read(file).map(|d| Scheme::parse(&String::from_utf8_lossy(&d))).unwrap_or_else(|e| {
            log::warn!("{file}: {e}");
            Scheme::default()
        })
    };
    let mut localize = Localize::default();
    for pattern in ["resource/valve_%language%.txt", "resource/gameui_%language%.txt", "resource/cstrike_%language%.txt"] {
        for file in fs.language_files(pattern) {
            match fs.read(&file) {
                Ok(data) => localize.add_file(&data),
                Err(e) => log::debug!("{file}: {e}"),
            }
        }
    }
    let mut screen = Screen::new(scheme("resource/TrackerScheme.res"), localize);
    screen.set_language(fs.language().unwrap_or("english"));
    screen.set_client_scheme(scheme("resource/ClientScheme.res"));
    screen
}

/// `TextMessageInit`: `titles.txt` through the game search path.
pub fn load_titles(fs: &FileSystem) -> Titles {
    fs.read("titles.txt").map(|d| Titles::parse(&gs_common::bytestr::decode(&d))).unwrap_or_else(|e| {
        log::warn!("titles.txt: {e}");
        Titles::default()
    })
}

pub struct HudHost<'a> {
    pub screen: &'a mut Screen,
    pub renderer: &'a mut Renderer,
    pub fs: &'a FileSystem,
    pub console: &'a mut Console,
    pub client: &'a mut Client,
    pub titles: &'a Titles,
    pub audio: Option<&'a mut Audio>,
    /// The engine's effects (`None` from console commands, which create no lights).
    pub effects: Option<&'a mut gs_effects::Effects>,
    /// The MOTD panel's browser.
    pub motd: Option<&'a mut crate::motd::MotdBrowser>,
    /// The plugins, for the HUD's extension hooks (`None` from console commands, which draw
    /// nothing).
    pub plugins: Option<PluginLink<'a>>,
    /// The chat line (`None` from console commands).
    pub chat: Option<&'a crate::notify::Chat>,
    /// The players' avatars (`None` without Steam, and from console commands).
    pub steam: Option<&'a gs_steam::SteamFriends>,
}

/// The plugins, with what their hooks' [`cs_plugin::Host`] borrows besides the HUD host's own
/// parts.
pub struct PluginLink<'a> {
    pub plugins: &'a mut cs_plugin::Plugins,
    pub env: PluginEnv<'a>,
    /// The plugins' HUD was updated this frame (at its first extension layer).
    pub updated: bool,
}

/// The parts of a [`cs_plugin::Host`] the HUD host does not hold.
#[derive(Clone, Copy)]
pub struct PluginEnv<'a> {
    pub window: &'a winit::window::Window,
    pub gpu: &'a gs_render::Gpu,
    /// The frames' format.
    pub format: wgpu::TextureFormat,
    pub commands: &'a std::cell::RefCell<Vec<String>>,
}

impl HudHost<'_> {
    /// The connected game server is on this machine or its local network (a LAN game).
    fn server_is_local(&self) -> bool {
        self.client.server_addr().is_some_and(|a| gs_common::net::is_local(std::net::IpAddr::V4(*a.ip())))
    }
}

/// The plugins' [`cs_plugin::Host`] from the HUD host's parts and `env`.
fn plugin_host<'a>(env: PluginEnv<'a>, fs: &'a FileSystem, console: &'a Console, screen: &'a Screen) -> cs_plugin::Host<'a> {
    cs_plugin::Host {
        window: env.window,
        device: &env.gpu.device,
        queue: &env.gpu.queue,
        format: env.format,
        fs,
        size: (screen.width, screen.height),
        cvars: &console.cvars,
        localize: &screen.localize,
        commands: env.commands,
    }
}

impl HudEngine for HudHost<'_> {
    fn screen(&mut self) -> &mut Screen {
        self.screen
    }
    fn draw_extensions(&mut self, hud: &cs_client::hud::Hud, layer: cs_client::hud::HudLayer) {
        let Some(mut link) = self.plugins.take() else { return };
        if !link.updated {
            let key_for = |command: &str| (0..=255u8).find(|&k| self.console.bindings.get(k).eq_ignore_ascii_case(command)).map(gs_console::keys::key_name).unwrap_or_default();
            let ours = link.plugins.own_players();
            let alive = |entity: usize| hud.players.get(entity).is_some_and(|player| !player.dead);
            let inputs = cs_plugin::HudInputs {
                weapons: self.client.protocol().current_frame().clientdata.weapons() as u32,
                weapon: Some(self.client.sim()).filter(|s| s.valid && s.weapon > 0).map(|s| s.weapon),
                key_for: &key_for,
                chat: self.chat.filter(|c| c.is_open()).map(|c| (c.target().eq_ignore_ascii_case("say_team"), c.typed())),
                server: self.client.server_addr(),
                team: hud.view_state(&*self).local_team,
                alive: &alive,
                ours: &ours,
            };
            link.plugins.update_hud(&plugin_host(link.env, self.fs, self.console, self.screen), hud, &*self, &inputs);
            link.updated = true;
        }
        link.plugins.draw_hud(self.renderer, self.screen, layer);
        self.plugins = Some(link);
    }

    fn place_text(&self, block: [i32; 4]) -> [i32; 2] {
        match &self.plugins {
            Some(link) => link.plugins.place_text(block, self.screen.height as i32),
            None => [block[0], block[1]],
        }
    }

    fn replaces(&self, element: cs_client::hud::HudElement) -> bool {
        self.plugins.as_ref().is_some_and(|link| link.plugins.replaces(element))
    }

    fn suppresses(&self, element: cs_client::hud::HudElement) -> bool {
        self.plugins.as_ref().is_some_and(|link| link.plugins.suppresses(element))
    }

    fn draw_crosshair(&mut self) {
        if let Some(link) = self.plugins.as_mut() {
            link.plugins.draw_crosshair(self.renderer, self.screen, &self.console.cvars);
        }
    }

    fn chat_line(&mut self, print: &cs_client::hud::ChatPrint) {
        if let Some(link) = self.plugins.as_mut() {
            link.plugins.chat_line(print);
        }
    }

    fn user_message(&mut self, hud: &cs_client::hud::Hud, name: &str, data: &[u8]) {
        let Some(link) = self.plugins.take() else { return };
        link.plugins.user_message(hud, &*self, name, data);
        self.plugins = Some(link);
    }

    /// The plugin's commands run with the console's, after the input.
    fn menu_input(&mut self, element: cs_client::hud::HudElement, input: cs_client::hud::MenuInput) -> cs_client::hud::MenuAction {
        let Some(link) = self.plugins.take() else { return cs_client::hud::MenuAction::Stay };
        let action = link.plugins.menu_input(&plugin_host(link.env, self.fs, self.console, self.screen), element, &input);
        self.plugins = Some(link);
        action
    }

    fn spr_load(&mut self, name: &str) -> SprHandle {
        self.screen.spr_load(name, &mut Loader { renderer: self.renderer, fs: self.fs })
    }

    fn load_image(&mut self, name: &str) -> Option<Image> {
        self.screen.load_image(name, &mut Loader { renderer: self.renderer, fs: self.fs })
    }

    fn read_file(&mut self, path: &str) -> Option<Vec<u8>> {
        self.fs.read(path).ok()
    }

    fn cvar(&self, name: &str) -> f32 {
        self.console.cvars.value(name)
    }

    fn cvar_string(&self, name: &str) -> String {
        self.console.cvars.string(name).to_owned()
    }

    /// `pfnClientCmd`: `Cbuf_AddText(text)`, then `Cbuf_AddText("\n")`.
    fn client_cmd(&mut self, text: &str) {
        self.console.add_text(text);
        self.console.add_text("\n");
    }

    fn server_cmd(&mut self, text: &str) {
        self.client.server_cmd(text, false);
    }

    fn console_print(&mut self, text: &str) {
        crate::notify::con_printf(text.trim_start_matches('\u{1}'));
    }

    fn player_info(&self, index: i32) -> Option<PlayerInfo> {
        let slot = usize::try_from(index).ok()?.checked_sub(1)?;
        if index > i32::from(self.client.protocol().maxclients) {
            return None;
        }
        let p = self.client.level().players.get(slot)?;
        if p.name.is_empty() {
            return None;
        }
        let info = InfoString::from_raw(&p.info, 512);
        let bot = info.get("*bot").is_some_and(|v| v.trim().parse::<i32>().unwrap_or(0) > 0);
        let thisplayer = slot == usize::from(self.client.protocol().playernum);
        let mut steam_id = info.get("*sid").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        // The local player is the Steam user, whatever id a server gives a LAN ticket of theirs
        // [INFERENCE: the original's ticket is always Steam's, so its `*sid` is].
        if thisplayer && !gs_steam::individual(steam_id) && self.client.steam_user_ticket() {
            steam_id = self.steam.map_or(steam_id, gs_steam::SteamFriends::steam_id);
        }
        Some(PlayerInfo { name: p.name.clone(), thisplayer, ping: p.ping, bot, steam_id })
    }

    fn avatar(&self, steam_id: u64) -> Option<Avatar> {
        self.steam?.avatar(steam_id).map(|a| Avatar { width: a.width, height: a.height, rgba: a.rgba })
    }

    fn play_sound(&mut self, name: &str, volume: f32) {
        if let Some(audio) = self.audio.as_deref_mut() {
            audio.hud_sound(chan::ITEM, name, volume, 100);
        }
    }

    fn play_sound_pitch(&mut self, name: &str, volume: f32, pitch: i32) {
        if let Some(audio) = self.audio.as_deref_mut() {
            audio.hud_sound(chan::ITEM, name, volume, pitch);
        }
    }

    fn play_sound_voice(&mut self, name: &str, volume: f32, pitch: i32) {
        if let Some(audio) = self.audio.as_deref_mut() {
            audio.hud_sound(chan::VOICE_BY_NAME, name, volume, pitch);
        }
    }

    fn text_message(&self, name: &str) -> Option<TextMessage> {
        self.titles.get(name).cloned()
    }

    fn max_clients(&self) -> i32 {
        i32::from(self.client.protocol().maxclients)
    }

    fn demo_playing_back(&self) -> bool {
        self.client.demo_playing()
    }

    fn level_name(&self) -> String {
        self.client.server_info().map(|i| i.map_model.clone()).unwrap_or_default()
    }

    fn local_userinfo(&self, key: &str) -> Option<String> {
        self.client.config.userinfo.get(key).map(str::to_owned)
    }

    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        self.client.rng().long(lo, hi)
    }

    fn create_light(&mut self, origin: [f32; 3], radius: f32, color: [u8; 3], die: f32) {
        if let Some(effects) = self.effects.as_deref_mut() {
            let dl = effects.alloc_dlight(0);
            dl.origin = origin;
            dl.radius = radius;
            dl.color = color;
            dl.die = die;
        }
    }

    fn player_unique_id(&self, index: i32) -> Option<[u8; 16]> {
        if index > i32::from(self.client.protocol().maxclients) {
            return None;
        }
        self.client.level().player_unique_id(index)
    }

    fn server_cmd_unreliable(&mut self, text: &str) {
        self.client.server_cmd(text, true);
    }

    fn game_dir_file(&self, name: &str) -> std::path::PathBuf {
        self.fs.game_dir().map_or_else(|| std::path::PathBuf::from(name), |d| d.join(name))
    }

    fn client_time(&self) -> f32 {
        self.client.time() as f32
    }

    fn motd_navigate(&mut self, url: &str) {
        let local = self.server_is_local();
        if let Some(browser) = self.motd.as_deref_mut() {
            browser.navigate(url, local);
        }
    }

    /// `motd_temp.html` in GAMECONFIG, written verbatim and loaded (`file:///…`), or deleted.
    fn motd_temp_file(&mut self, html: Option<&str>) {
        match html {
            Some(page) => {
                if let Err(e) = self.fs.write("motd_temp.html", gs_fs::PathId::GameConfig, &gs_common::bytestr::encode(page)) {
                    log::debug!("motd_temp.html: {e}");
                }
                let local = self.server_is_local();
                if let Some(browser) = self.motd.as_deref_mut() {
                    browser.load_html(page, local);
                }
            }
            None => {
                self.fs.remove("motd_temp.html", Some(gs_fs::PathId::GameConfig));
            }
        }
    }

    fn motd_shows_pages(&self) -> bool {
        self.motd.as_deref().is_some_and(crate::motd::MotdBrowser::shows_pages)
    }

    fn cvar_set(&mut self, name: &str, value: &str) {
        if self.console.cvars.direct_set(name, value) == gs_console::cvar::SetResult::Missing {
            log::debug!("Cvar_Set: variable {name} not found");
        }
    }

    fn cvar_set_value(&mut self, name: &str, value: f32) {
        self.console.cvars.set_value_only(name, value);
    }

    fn spectate_only(&self) -> bool {
        self.client.spectator()
    }

    fn key_for_binding(&self, binding: &str) -> Option<u8> {
        self.console.bindings.lookup(binding)
    }

    fn entity(&self, index: i32) -> Option<cs_client::view::SpecEntity> {
        crate::spectate::spec_entity(self.client, index)
    }

    fn trace_line(&self, start: [f32; 3], end: [f32; 3], ignore: i32) -> HudTrace {
        let Some(world) = self.client.world() else { return HudTrace { fraction: 1.0, endpos: end, ent: -1 } };
        let physents = self.client.event_physents(-1);
        let tr = gs_pmove::trace::player_trace(world, &physents, 2, start, end, 0, ignore);
        HudTrace { fraction: tr.fraction, endpos: tr.endpos, ent: tr.ent }
    }

    fn map_entities(&self) -> Option<String> {
        let lump = &self.client.level().entity_lump;
        (!lump.is_empty()).then(|| lump.clone())
    }

    fn ev_play_sound(&mut self, ent: i32, origin: [f32; 3], channel: i32, sample: &str, volume: f32, attn: f32, flags: i32, pitch: i32) {
        if let Some(audio) = self.audio.as_deref_mut() {
            let request = crate::audio::SoundRequest::Play { ent, origin, channel, sample: sample.to_owned(), volume, attenuation: attn, flags, pitch };
            audio.request(&request, cs_plugin::SoundFrom::Client);
        }
    }

    /// `pfnFilteredClientCmd`: `CL_FilteredCmdAllowed`, then the filtered buffer.
    fn filtered_client_cmd(&mut self, text: &str) {
        let policy = gs_console::stufftext::StuffPolicy {
            single_player: self.client.protocol().maxclients == 1 && !self.client.demo_playing(),
            filter: self.console.cvars.value("cl_filterstuffcmd") > 0.0,
            ..Default::default()
        };
        if gs_console::stufftext::valid_stuff_text(text, policy) {
            self.console.add_filtered_text(text);
            self.console.add_filtered_text("\n");
        }
    }
}
