//! The client's events of a frame (level loads, prints, messages for the HUD, sounds) and the
//! demo player's items.

use super::*;

impl Running {
    pub(super) fn handle_events(&mut self) {
        // The EV_Fire* shell offsets and MsgFunc_Brass read cl_righthand (0 = left hand); the
        // corpse and smoke handlers cl_corpsestay and fastsprites; the studio renderer
        // cl_shadows and the cl_minmodels team models (with g_PlayerExtraInfo's teams).
        {
            let cv = &self.console.cvars;
            self.client_events.right_hand = cv.value("cl_righthand") != 0.0;
            self.client_events.corpse_stay = cv.value("cl_corpsestay");
            self.client_events.fast_sprites = cv.value("fastsprites");
            self.effects.cvars.corpse_stay = cv.value("cl_corpsestay");
            self.studio.shadows = cv.value("cl_shadows") != 0.0;
            let mm = &mut self.studio.min_models;
            mm.value = cv.value("cl_minmodels");
            mm.min_t = cv.value("cl_min_t");
            mm.min_ct = cv.value("cl_min_ct");
            mm.players.resize(self.hud.players.len(), (0, false));
            for (slot, p) in mm.players.iter_mut().zip(&self.hud.players) {
                *slot = (p.teamnumber, p.vip);
            }
        }
        while let Some(event) = self.client.poll_event() {
            match event {
                ClientEvent::Connected(info) => {
                    // CL_ClearState: the replayed view goes with the old level; cl.viewangles
                    // start at zero.
                    self.replay = None;
                    self.angles = Vec3::ZERO;
                    self.studio.new_level();
                    self.studio_handles.clear();
                    self.registry.clear();
                    self.effects.clear();
                    // CHud::VidInit → ResetParticles.
                    self.client_events.particleman.reset();
                    self.pvs.clear();
                    self.renderer.clear_models();
                    // CL_ParseServerInfo: r_decals = mp_decals in multiplayer, sp_decals otherwise.
                    let source = if info.maxclients > 1 { "mp_decals" } else { "sp_decals" };
                    let v = self.console.cvars.value(source);
                    let text = if v == v.trunc() { format!("{}", v as i32) } else { format!("{v:.6}") };
                    self.console.cvars.direct_set("r_decals", &text);
                    // CL_ClearState: cl.paused (the client's level state has cl.intermission).
                    self.paused = false;
                    // SCR_BeginLoadingPlaque → Con_ClearNotify.
                    notify::clear_notify();
                    if let Some(audio) = &mut self.audio {
                        audio.new_level(info.maxclients);
                    }
                    // The renderer's world goes with the old level; R_NewMap loads the new one.
                    self.map = None;
                    self.entered = None;
                }
                ClientEvent::NewMap(map) => self.load_map(&map),
                ClientEvent::EnteredGame => {
                    let t = self.realtime;
                    self.entered = Some(t);
                    // SCR_EndLoadingPlaque → Con_ClearNotify.
                    notify::clear_notify();
                    self.in_game_since = Some(t);
                    self.next_command_at = t + 1.0;
                    if self.map.is_none()
                        && let Some(map) = self.client.server_info().map(|i| i.map_model.clone())
                    {
                        self.load_map(&map);
                    }
                    let world = self.client.world().cloned();
                    self.registry.load(&self.fs, &mut self.renderer, self.client.level(), world.as_deref());
                    // Mod_LoadStudioModel uploads a precached model's textures at registration;
                    // uploading them at its first draw instead dropped frames mid-fight.
                    let models: Vec<Arc<StudioModel>> = self.client.level().studio.iter().flatten().cloned().collect();
                    for model in models {
                        let key = Arc::as_ptr(&model) as usize;
                        if !self.studio_handles.contains_key(&key) {
                            let handle = self.renderer.upload_studio(model.clone());
                            self.studio_handles.insert(key, (model, handle));
                        }
                    }
                    // The renderer's level sprites are gone: the overview's map image too, the
                    // plugins' white texel.
                    self.overview_sprite = None;
                    self.plugin_white = None;
                    self.hud.overview_level_loaded();
                    if let Some(audio) = &mut self.audio {
                        audio.precache(&self.client.level().sounds);
                    }
                    // The scheme fonts the panels get, made while loading rather than at a first paint.
                    self.screen.preload_fonts();
                    // HUD_VidInit after the level's resources are known.
                    let (hud, mut eng) = self.hud_host();
                    hud.vid_init(&mut eng);
                    // GameUI's ConnectToServer on becoming active (game dir not "valve").
                    self.console.add_text("mp3 stop\n");
                    // The level's uploads reach the GPU behind the loading plaque, not in the first frame.
                    self.renderer.finish_uploads();
                }
                ClientEvent::StuffText(text) => {
                    log::debug!("[stufftext] {}", text.trim_end());
                    // The plugins' say over it first (not in a playback: a demo's is its own).
                    let text = if self.client.demo_playing() { text } else { self.plugins.server_text(&self.console.cvars, text, self.entered.map(|at| (self.realtime - at) as f32)) };
                    if text.is_empty() {
                        continue;
                    }
                    // ValidStuffText's single-player bypass is off in a playback.
                    let single_player = self.client.protocol().maxclients == 1 && !self.client.demo_playing();
                    let policy = StuffPolicy { single_player, ..StuffPolicy::default() };
                    let (console, mut host) = self.console_host();
                    console.stuff_text(&mut host, &text, policy);
                }
                ClientEvent::Disconnected(reason) => {
                    println!("Disconnected: {reason}");
                    // CL_Disconnect → CL_ClearState: cl.viewangles back to zero.
                    self.angles = Vec3::ZERO;
                    if let Some(audio) = &mut self.audio {
                        audio.stop_all();
                    }
                }
                ClientEvent::Print(text) => notify::con_printf(&text),
                ClientEvent::Ui(e) => self.ui_events.push(e),
                ClientEvent::DevPrint(text) => {
                    if self.console.cvars.value("developer") != 0.0 {
                        notify::con_dprintf(&text);
                    }
                }
                ClientEvent::Demo(item) => self.demo_item(item),
                ClientEvent::Execute(text) => {
                    self.console.add_text(&text);
                    self.run_console();
                }
                ClientEvent::InsertText(text) => self.console.insert_text(&text),
                ClientEvent::SetCvar { name, value } => {
                    let (console, mut host) = self.console_host();
                    console.direct_set(&mut host, &name, &value);
                }
                // CL_Move's own Cvar_Set: the client already updated itself and the userinfo.
                ClientEvent::CvarMirror { name, value } => {
                    if self.console.cvars.direct_set(&name, &value) == gs_console::cvar::SetResult::Missing {
                        log::debug!("Cvar_Set: variable {name} not found");
                    }
                }
                ClientEvent::Quit => self.quit = true,
                ClientEvent::AddText(text) => self.console.add_text(&text),
                ClientEvent::CustomizationRemoved(slot) => self.renderer.remove_custom_decals(slot),
                // Con_NPrintf: four seconds, white.
                ClientEvent::NPrintf { slot, text } => self.nprint.nxprintf(slot, 4.0, [1.0, 1.0, 1.0], &text, self.realtime),
                // svc_director → HUD_DirectorMessage.
                ClientEvent::Message(ServerMessage::Director(data)) => {
                    let (hud, mut eng) = self.hud_host();
                    hud.director_message(&data, &mut eng);
                }
                // CL_ParseServerMessage's guard: a WeaponList over 123 bytes is dropped (the
                // exception is Half-Life itself, app 70).
                ClientEvent::Message(ServerMessage::UserMessage { name, data, .. }) if name.eq_ignore_ascii_case("WeaponList") && data.len() > 123 => {
                    notify::con_printf("Malformed WeaponList request, ignoring\n");
                }
                ClientEvent::Message(ServerMessage::UserMessage { name, data, .. }) => {
                    log::debug!("usermsg {name} {data:?}");
                    let handled = {
                        let (hud, mut eng) = self.hud_host();
                        hud.msg(&name, &data, &mut eng)
                    };
                    match name.as_str() {
                        "ShadowIdx" => {
                            if let Some(&b) = data.first_chunk::<4>() {
                                self.shadow_sprite = i32::from_le_bytes(b);
                            }
                        }
                        // CHudSpectator::DeathMessage: the local player's death gets the
                        // dramatic final shot.
                        "DeathMsg" => {
                            if data.get(1).is_some_and(|&victim| usize::from(victim) == usize::from(self.client.protocol().playernum) + 1) {
                                self.hud.observer.observer_flags = cs_client::view::drc_flag::DRAMATIC | cs_client::view::drc_flag::FINAL;
                                self.view_state.reset_chase_cam();
                            }
                        }
                        // CHud::MsgFunc_SetFOV: g_lastFOV.
                        "SetFOV" => {
                            if let Some(&fov) = data.first() {
                                self.last_fov = f32::from(fov);
                            }
                        }
                        "Brass" | "ClCorpse" => {
                            let env = ClientEnv { registry: &self.registry, client: &self.client, pvs: &self.pvs };
                            let (viewheight, attachments) = (self.client.sim().viewheight, self.view_attachments());
                            let mut host = EventHost::new(&self.client, &mut self.effects, env, viewheight, attachments);
                            host.solid_players = self.console.cvars.value("cl_solid_players") != 0.0;
                            if name == "Brass" {
                                self.client_events.brass_message(&mut host, &data);
                            } else {
                                self.client_events.corpse_message(&mut host, &data, &self.studio.min_models);
                            }
                            let sounds = host.out.sounds;
                            self.play_requests(&sounds);
                        }
                        // CHudHealth::MsgFunc_ReceiveW.
                        "ReceiveW" => self.client_events.environment.receive_w(&data),
                        // CHud::MsgFunc_InitHUD → CEnvironment::Initialize.
                        "InitHUD" => {
                            let styles = [gs_render::camera::NORMAL_STYLE; 64];
                            let host = ParticleHost { env: ClientEnv { registry: &self.registry, client: &self.client, pvs: &self.pvs }, styles: &styles };
                            let cl_weather = self.console.cvars.value("cl_weather");
                            self.client_events.environment.initialize(&mut self.effects, &host, self.client.time() as f32, cl_weather);
                        }
                        _ if handled => {}
                        _ => log::trace!("unhandled user message {name}"),
                    }
                }
                ClientEvent::Message(ServerMessage::TempEntity(te)) => {
                    log::debug!("{te:?}");
                    let te = self.grenade_explosion(te).and_then(|te| self.blood(te));
                    let env = ClientEnv { registry: &self.registry, client: &self.client, pvs: &self.pvs };
                    if let Some(te) = te {
                        self.effects.temp_entity(&env, &te);
                    }
                }
                ClientEvent::Message(ServerMessage::Particle { origin, dir, count, color }) => {
                    self.effects.run_particle_effect(origin, dir, i32::from(color), i32::from(count));
                }
                // svc_finale / svc_cutscene: a center print (cl.intermission is the client's).
                ClientEvent::Message(ServerMessage::Finale(text) | ServerMessage::Cutscene(text)) => {
                    self.center.print(&text, self.console.cvars.value("scr_centertime"), self.client.time());
                }
                ClientEvent::Message(ServerMessage::CenterPrint(text)) => {
                    self.center.print(&text, self.console.cvars.value("scr_centertime"), self.client.time());
                }
                // Parse_svc_sendextrainfo: sv_cheats mirrored, the fallback directory mounted.
                ClientEvent::Message(ServerMessage::SendExtraInfo { fallback_dir, cheats }) => {
                    self.console.cvars.direct_set("sv_cheats", if cheats { "1" } else { "0" });
                    if !fallback_dir.is_empty() && !self.fs.add_fallback_game_dir(&fallback_dir) {
                        log::warn!("svc_sendextrainfo: refused fallback directory {fallback_dir:?}");
                    }
                }
                ClientEvent::Message(ServerMessage::Sound(s)) => {
                    // A flashbang goes off with one of its two sounds, at the grenade.
                    if let gs_protocol::messages::SoundName::Precache(index) = s.sound
                        && self.client.level().sounds.get(usize::from(index)).and_then(Option::as_deref).is_some_and(|name| FLASHBANG_SOUNDS.iter().any(|f| name.eq_ignore_ascii_case(f)))
                        && (self.plugins.takes(cs_plugin::Takeover::GrenadeExplosions) || self.plugins.takes(cs_plugin::Takeover::ScreenFlash))
                    {
                        let detonation = self.detonation(cs_plugin::Grenade::Flashbang, s.origin);
                        self.detonations.push(detonation);
                    }
                    if let Some(audio) = &mut self.audio {
                        audio.precache(&self.client.level().sounds);
                        audio.server_sound(&s);
                    }
                }
                ClientEvent::Message(ServerMessage::SpawnStaticSound(s)) => {
                    if let Some(audio) = &mut self.audio {
                        audio.precache(&self.client.level().sounds);
                        audio.static_sound(&s);
                    }
                }
                ClientEvent::Message(ServerMessage::StopSound { entity, channel }) => {
                    if let Some(audio) = &mut self.audio {
                        audio.stop(i32::from(entity), i32::from(channel));
                    }
                }
                // Parse_svc_cdtrack: the second byte is never read; always looped. A demo's
                // forced track wins while recording or playing.
                ClientEvent::Message(ServerMessage::CdTrack { track, .. }) => {
                    let demo = &self.client.demo;
                    let forced = (demo.playing() || demo.recording()) && demo.forcetrack != -1;
                    let track = if forced { demo.forcetrack } else { i32::from(track) };
                    if let Some(audio) = &mut self.audio {
                        audio.music_play(track, true);
                    }
                }
                // Parse_svc_setpause (not a career match): the music follows the pause.
                ClientEvent::Message(ServerMessage::SetPause(paused)) => {
                    self.paused = paused;
                    self.plugins.pause(paused);
                    if let Some(audio) = &mut self.audio {
                        audio.music_pause(paused);
                    }
                }
                // Parse_svc_voiceinit: the codec name is read and discarded (Voice_Init("", q)).
                ClientEvent::Message(ServerMessage::VoiceInit { .. }) => {
                    if let Some(audio) = &mut self.audio {
                        audio.voice_init(&self.console);
                    }
                }
                // Parse_svc_voicedata: sender + 1 must be below cl.num_entities.
                ClientEvent::Message(ServerMessage::VoiceData { sender, data }) => {
                    let ent = i32::from(sender) + 1;
                    if (ent as usize) < self.client.entities().num_entities() {
                        let local = ent == i32::from(self.client.protocol().playernum) + 1;
                        if let Some(audio) = &mut self.audio {
                            audio.voice_data(&self.console, ent, local, &data);
                        }
                        // Not in the original: the plugins hear the others.
                        if !local {
                            self.plugins.voice_data(ent as usize, &data);
                        }
                    }
                }
                // Parse_svc_roomtype: Cvar_SetValue("room_type").
                ClientEvent::Message(ServerMessage::RoomType(v)) => {
                    self.console.cvars.direct_set("room_type", &v.to_string());
                }
                ClientEvent::Message(msg) => log::trace!("{msg:?}"),
            }
        }
        let (set, add_yaw) = self.client.take_view_angles();
        if let Some(a) = set {
            self.angles = Vec3::from(a);
        }
        self.angles.y += add_yaw;
    }

    /// A demo frame the engine hands on (`CL_GetDemoMessage`'s types 3, 4, 8, 9 and the
    /// segment actions).
    fn demo_item(&mut self, item: DemoItem) {
        match item {
            // CL_FilteredCmdAllowed (no single-player bypass in a playback), then the filtered
            // buffer.
            DemoItem::Command(text) => {
                let policy = StuffPolicy { filter: self.console.cvars.value("cl_filterstuffcmd") > 0.0, ..StuffPolicy::default() };
                if gs_console::stufftext::valid_stuff_text(&text, policy) {
                    self.console.add_filtered_text(&text);
                    self.console.add_filtered_text("\n");
                }
            }
            // ClientDLL_DemoUpdateClientData: HUD_UpdateClientData on the recorded data; its
            // angles become cl.viewangles (not HLTV) and its FOV scr_fov_value.
            DemoItem::ClientData(cd) => {
                let fov = self.hud_update_client_data(cd.origin, cd.viewangles, cd.weapons);
                if !self.client.spectator() {
                    self.angles = Vec3::from(cd.viewangles);
                }
                self.scr_fov = fov as f32;
            }
            // CL_DemoReadSound: on the local player at cl.simorg, with the file's volume and
            // attenuation swapped.
            DemoItem::Sound { channel, sample, volume, attenuation, flags, pitch } => {
                let ent = i32::from(self.client.protocol().playernum) + 1;
                let origin = self.replay.map_or(self.client.sim().origin, |(rp, _)| rp.simorg);
                let request = SoundRequest::Play { ent, origin, channel, sample, volume: attenuation, attenuation: volume, flags, pitch };
                self.play_requests(&[request]);
            }
            // Demo_ReadBuffer: type 1 is the zoom HUD_GetFOV replays; type 0 (the HL sniper
            // record) has no reader in CS.
            DemoItem::Buffer(buf) => {
                let word = |o: usize| buf.get(o..o + 4).map_or([0; 4], |b| [b[0], b[1], b[2], b[3]]);
                match i32::from_le_bytes(word(0)) {
                    0 => {}
                    1 => self.demo_zoom = f32::from_le_bytes(word(4)),
                    _ => {
                        if self.console.cvars.value("developer") != 0.0 {
                            notify::con_printf("Unknown demo buffer type, skipping.\n");
                        }
                    }
                }
            }
            DemoItem::EngineText(text) => self.console.add_text(&text),
            // SetDemoMessage + CL_HudMessage("__DEMOMESSAGE__"): HudText with the engine's
            // own titles entry.
            DemoItem::Title(text) => {
                self.titles.set(gs_draw::titles::TextMessage {
                    effect: 0,
                    color1: [255; 4],
                    color2: [255; 4],
                    x: -1.0,
                    y: -1.0,
                    fadein: 0.01,
                    fadeout: 1.0,
                    holdtime: 2.0,
                    fxtime: 0.0,
                    name: "__DEMOMESSAGE__".into(),
                    message: text,
                });
                let (hud, mut eng) = self.hud_host();
                hud.msg("HudText", b"__DEMOMESSAGE__", &mut eng);
            }
            DemoItem::Event { .. } | DemoItem::WeaponAnim { .. } | DemoItem::Fade(_) => {}
        }
    }
}

/// `CGrenade::Explode3`'s explosion sprites (`g_sModelIndexFireball3`, then `Fireball2`), the
/// first 20 above the grenade, and how long after and how far under it its smoke puff comes
/// (`Smoke3_C`: 0.55 s, 5 under).
const HE_SPRITES: [&str; 2] = ["sprites/fexplo.spr", "sprites/eexplo.spr"];
const HE_SPRITE_ABOVE: f32 = 20.0;
const HE_SMOKE: (f64, f32) = (1.0, 8.0);
/// Its second sprite comes with the first (the same message), up to 64 off it across and 35
/// above the grenade.
const HE_SECOND: (f64, f32) = (0.1, 72.0);
/// `CGrenade::Explode3` puts the explosion `(dmg − 24) × 0.6` out of the surface under the
/// grenade (an HE grenade's `dmg` is 100), which is found again within this much of that.
const HE_PULL: f32 = 45.6;
const HE_PULL_SLACK: f32 = 1.5;
/// Its scorch mark (`UTIL_DecalTrace` of `Explode3`'s trace, 32 under the grenade at most) comes
/// with them, this near the grenade.
const HE_SCORCH: f32 = 48.0;
/// `CGrenade::Explode2` (the bomb, `cs.so` `0x9a0b0`): its first `TE_SPRITE` is
/// `g_sModelIndexFireball3` 10 under the explosion at brightness 150; then come
/// `g_sModelIndexFireball2` three times and `g_sModelIndexFireball` once, each up to 512 off it
/// across and 10 up or down, and with them the scorch under the bomb; `Smoke2`'s puff 0.85 s
/// after, at the explosion. The explosion is pulled `(dmg − 24) × 0.6` off the surface the bomb
/// lies on (hundreds of units for the map's bomb damage): the bomb is found where its entity
/// (`models/w_c4.mdl`) was, else under the explosion.
const BOMB_FIRST: (&str, u8) = ("sprites/fexplo.spr", 150);
const BOMB_SPRITES: [&str; 3] = ["sprites/fexplo.spr", "sprites/eexplo.spr", "sprites/zerogxplode.spr"];
const BOMB_BELOW: f32 = 10.0;
const BOMB_SPREAD: [f32; 2] = [512.0, 10.0];
const BOMB_MODEL: &str = "models/w_c4.mdl";
const BOMB_REACH: f32 = 1024.0;
const BOMB_SMOKE: (f64, f32) = (1.5, 64.0);
/// `CGrenade::Explode`'s sounds of a flashbang.
const FLASHBANG_SOUNDS: [&str; 2] = ["weapons/flashbang-1.wav", "weapons/flashbang-2.wav"];
/// `CBaseGrenade::Detonate`'s trace for the ground under a grenade: from 8 above it, 32 down.
const GROUND_TRACE: (f32, f32) = (8.0, 32.0);

/// An explosion a plugin draws: where its first sprite was, when, and whether the bomb's.
#[derive(Debug, Clone, Copy)]
pub(super) struct Exploded {
    at: [f32; 3],
    when: f64,
    bomb: bool,
}

impl Running {
    /// A grenade's detonation at `origin` for the plugins: the ground under it and whether it
    /// is in water.
    fn detonation(&self, grenade: cs_plugin::Grenade, origin: [f32; 3]) -> cs_plugin::Detonation {
        let start = [origin[0], origin[1], origin[2] + GROUND_TRACE.0];
        let end = [start[0], start[1], start[2] - GROUND_TRACE.1];
        let ground = self.client.trace_hit_texture(0, start, end).map_or(0, |name| self.client.texture_type(&name));
        let contents = self.client.point_contents(origin);
        cs_plugin::Detonation { grenade, origin, ground, in_water: (gs_world::contents::LAVA..=gs_world::contents::WATER).contains(&contents) }
    }

    /// Where an HE grenade lay as it went off, by where its explosion is (`exploded`):
    /// `CGrenade::Explode3` pulls the explosion out of the surface under the grenade
    /// ([`HE_PULL`] along its normal). The surface that far under it, when there is one; else
    /// (a grenade in the air) where it is.
    fn grenade_rest(&self, exploded: [f32; 3]) -> [f32; 3] {
        let under = [exploded[0], exploded[1], exploded[2] - HE_PULL * 2.0];
        let Some(tr) = self.client.trace(exploded, under, 2, gs_pmove::trace::trace_flags::STUDIO_IGNORE).filter(|tr| tr.fraction < 1.0 && !tr.startsolid) else { return exploded };
        let n = tr.plane_normal;
        let off = (0..3).map(|k| (exploded[k] - tr.endpos[k]) * n[k]).sum::<f32>();
        if (off - HE_PULL).abs() > HE_PULL_SLACK {
            return exploded;
        }
        [exploded[0] - n[0] * off, exploded[1] - n[1] * off, exploded[2] - n[2] * off]
    }

    /// Where the bomb lay as it went off, its explosion's first sprite at `first`: its entity
    /// nearest (within [`BOMB_REACH`]), else the surface under the explosion.
    fn bomb_rest(&self, first: [f32; 3]) -> [f32; 3] {
        let exploded = [first[0], first[1], first[2] + BOMB_BELOW];
        let level = self.client.level();
        let entities = self.client.entities();
        let nearest = (1..entities.num_entities())
            .filter_map(|i| entities.get(i))
            .filter(|e| level.model_name(e.curstate.modelindex()).is_some_and(|m| m.eq_ignore_ascii_case(BOMB_MODEL)))
            .map(|e| (e.origin, (0..3).map(|k| (e.origin[k] - exploded[k]).powi(2)).sum::<f32>().sqrt()))
            .filter(|(_, d)| *d <= BOMB_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((origin, _)) = nearest {
            return origin;
        }
        let under = [exploded[0], exploded[1], exploded[2] - BOMB_REACH];
        self.client.trace(exploded, under, 2, gs_pmove::trace::trace_flags::STUDIO_IGNORE).filter(|tr| tr.fraction < 1.0 && !tr.startsolid).map_or(exploded, |tr| tr.endpos)
    }

    /// `te` as the engine still shows it where a plugin draws an explosion (an HE grenade's,
    /// the bomb's; [`cs_plugin::Plugin::explosion`], asked at its first sprite): an HE
    /// grenade's explosions without their sprites, lights and particles (scale 0:
    /// `R_Explosion` then only sounds), the bomb's sprites not at all; the first noted for the
    /// plugins; their smoke puffs and scorch not at all.
    fn grenade_explosion(&mut self, te: gs_protocol::messages::TempEntity) -> Option<gs_protocol::messages::TempEntity> {
        use gs_protocol::messages::TempEntity as T;
        if !self.plugins.takes(cs_plugin::Takeover::GrenadeExplosions) {
            return Some(te);
        }
        let now = self.client.time();
        self.exploded.retain(|e| now - e.when < HE_SMOKE.0.max(BOMB_SMOKE.0));
        let near = |e: &Exploded, origin: [f32; 3], across: f32, up: f32| (0..2).all(|k| (origin[k] - e.at[k]).abs() <= across) && (origin[2] - e.at[2]).abs() <= up;
        match te {
            T::Explosion { origin, sprite, frame_rate, flags, .. } => {
                let name = self.client.level().model_name(i32::from(sprite));
                let Some(which) = HE_SPRITES.iter().position(|s| name.is_some_and(|n| n.eq_ignore_ascii_case(s))) else { return Some(te) };
                if which == 0 {
                    let at = [origin[0], origin[1], origin[2] - HE_SPRITE_ABOVE];
                    let detonation = self.detonation(cs_plugin::Grenade::Explosive, self.grenade_rest(at));
                    if !self.plugins.explosion(&detonation) {
                        return Some(te);
                    }
                    self.detonations.push(detonation);
                    self.exploded.push(Exploded { at, when: now, bomb: false });
                } else if !self.exploded.iter().any(|e| !e.bomb && now - e.when < HE_SECOND.0 && near(e, origin, HE_SECOND.1, HE_SECOND.1)) {
                    return Some(te);
                }
                Some(T::Explosion { origin, sprite, scale: 0.0, frame_rate, flags })
            }
            T::Sprite { origin, sprite, brightness, .. } => {
                let name = self.client.level().model_name(i32::from(sprite)).map(str::to_ascii_lowercase);
                let Some(name) = name.filter(|n| BOMB_SPRITES.contains(&n.as_str())) else { return Some(te) };
                if name == BOMB_FIRST.0 && brightness == BOMB_FIRST.1 {
                    let detonation = self.detonation(cs_plugin::Grenade::Bomb, self.bomb_rest(origin));
                    if !self.plugins.explosion(&detonation) {
                        return Some(te);
                    }
                    self.detonations.push(detonation);
                    self.exploded.push(Exploded { at: [origin[0], origin[1], origin[2] + BOMB_BELOW], when: now, bomb: true });
                    return None;
                }
                let theirs = self.exploded.iter().any(|e| e.bomb && now - e.when < HE_SECOND.0 && near(e, origin, BOMB_SPREAD[0] + 1.0, BOMB_SPREAD[1] + BOMB_BELOW + 1.0));
                (!theirs).then_some(te)
            }
            T::Smoke { origin, .. } if self.exploded.iter().any(|e| if e.bomb { now - e.when < BOMB_SMOKE.0 && near(e, origin, BOMB_SMOKE.1, BOMB_SMOKE.1) } else { near(e, origin, HE_SMOKE.1, HE_SMOKE.1) }) => None,
            // Their scorch marks, where the plugin places the world's decals: its own
            // explosions leave theirs.
            T::WorldDecal { origin, texture } | T::Decal { origin, texture, .. }
                if self.plugins.takes(cs_plugin::Takeover::ImpactDecals)
                    && self.exploded.iter().any(|e| now - e.when < HE_SECOND.0 && near(e, origin, if e.bomb { BOMB_REACH } else { HE_SCORCH }, if e.bomb { BOMB_REACH } else { HE_SCORCH }))
                    && self.client.level().decals.get(usize::from(texture)).and_then(Option::as_deref).is_some_and(|name| name.to_ascii_lowercase().starts_with("{scorch")) =>
            {
                None
            }
            other => Some(other),
        }
    }
}
