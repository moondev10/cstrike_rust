//! Client movement prediction: `CL_SetSolidEntities` / `CL_SetSolidPlayers`, `CL_PredictMove`,
//! `CL_RunUsercmd` and prediction-error smoothing (docs/re/movement.md §B.12, §C.3, §C.4).

use std::sync::Arc;

use gs_common::rng::EngineRng;
use gs_pmove::math::{Vec3, length};
use gs_pmove::{PLAYER_MAXS, PLAYER_MINS, Physent, PlayerMove, PmContext, PmSound, StuckState, StudioPhys, TextureTypes, pm_move};
use gs_protocol::delta::Delta;
use gs_protocol::messages::MoveVars;
use gs_protocol::state::Frame;
use gs_protocol::structs::{ClientData, EntityState, UserCmd};
use gs_studio::StudioModel;
use gs_world::World;

use crate::entities::Entities;
use crate::events::EventQueue;
use crate::postrun::{PostRunCmd, PredRecord, WeaponEnv, WeaponFields};
use crate::predlog::{PredLog, ServerState};

const UPDATE_MASK: u32 = 63;
const FL_ONGROUND: i32 = 0x200;
const FL_FROZEN: i32 = 0x1000;
const FL_DUCKING: i32 = 0x4000;
const IN_DUCK: u16 = 4;
const FL_BASEVELOCITY: i32 = 0x40_0000;
const EF_NODRAW: i32 = 0x80;
const SOLID_BBOX: i32 = 2;
const SOLID_BSP: i32 = 4;
const CONTENTS_LADDER: i32 = -16;

/// `entity_state_t` fields of the local player that prediction uses.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayerFields {
    pub number: i32,
    pub origin: Vec3,
    pub angles: Vec3,
    pub basevelocity: Vec3,
    pub friction: f32,
    pub gravity: f32,
    pub usehull: i32,
    pub oldbuttons: i32,
    pub movetype: i32,
    pub effects: i32,
    pub step_left: i32,
    pub fall_velocity: f32,
}

/// `clientdata_t` fields prediction reads and writes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ClientFields {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub viewmodel: i32,
    pub punchangle: Vec3,
    pub flags: i32,
    pub waterlevel: i32,
    pub watertype: i32,
    pub view_ofs: Vec3,
    pub health: f32,
    pub in_duck: bool,
    pub time_step_sound: i32,
    pub duck_time: i32,
    pub swim_time: i32,
    pub waterjumptime: i32,
    pub maxspeed: f32,
    pub deadflag: i32,
    pub iuser: [i32; 4],
    pub fuser: [f32; 4],
    pub vuser: [Vec3; 4],
    /// Active weapon id (`m_iId`).
    pub m_id: i32,
    /// `ammo_shells`, `ammo_nails`, `ammo_cells`, `ammo_rockets`.
    pub ammo: [i32; 4],
    /// `m_flNextAttack`.
    pub next_attack: f32,
    pub fov: f32,
    pub weaponanim: i32,
}

impl ClientFields {
    pub(crate) fn from_clientdata(cd: &ClientData) -> Self {
        Self {
            origin: cd.origin(),
            velocity: cd.velocity(),
            viewmodel: cd.viewmodel(),
            punchangle: cd.punchangle(),
            flags: cd.flags(),
            waterlevel: cd.waterlevel(),
            watertype: cd.watertype(),
            view_ofs: cd.view_ofs(),
            health: cd.health(),
            in_duck: cd.in_duck() != 0,
            time_step_sound: cd.time_step_sound(),
            duck_time: cd.duck_time(),
            swim_time: cd.swim_time(),
            waterjumptime: cd.waterjumptime(),
            maxspeed: cd.maxspeed(),
            deadflag: cd.deadflag(),
            iuser: [cd.iuser1(), cd.iuser2(), cd.iuser3(), cd.iuser4()],
            fuser: [cd.fuser1(), cd.fuser2(), cd.fuser3(), cd.fuser4()],
            vuser: [cd.vuser1(), cd.vuser2(), cd.vuser3(), cd.vuser4()],
            m_id: cd.m_id(),
            ammo: [cd.ammo_shells(), cd.ammo_nails(), cd.ammo_cells(), cd.ammo_rockets()],
            next_attack: cd.next_attack(),
            fov: cd.fov(),
            weaponanim: cd.weaponanim(),
        }
    }
}

/// The weapon slots the client predicts (`weapon_data_t` 0..31).
pub const PREDICTED_WEAPONS: usize = 32;

/// `local_state_t`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LocalState {
    pub player: PlayerFields,
    pub client: ClientFields,
    pub weapons: [WeaponFields; PREDICTED_WEAPONS],
}

impl LocalState {
    /// The float fields of `clientdata_t` the prediction carries, over `cd` (a copy of the
    /// server's): what the wire's precision is compared on. The moved origin is the player's.
    fn clientdata_floats(&self, cd: &mut ClientData) {
        let c = &self.client;
        cd.set_origin(self.player.origin);
        cd.set_velocity(c.velocity);
        cd.set_punchangle(c.punchangle);
        cd.set_view_ofs(c.view_ofs);
        cd.set_maxspeed(c.maxspeed);
        cd.set_next_attack(c.next_attack);
        let [f1, f2, f3, f4] = c.fuser;
        cd.set_fuser1(f1);
        cd.set_fuser2(f2);
        cd.set_fuser3(f3);
        cd.set_fuser4(f4);
    }

    /// The player's `entity_state_t` floats the prediction carries, over `state` (the server's).
    fn player_floats(&self, state: &mut EntityState) {
        state.set_basevelocity(self.player.basevelocity);
        state.set_friction(self.player.friction);
        state.set_gravity(self.player.gravity);
    }
}

/// Predicted view inputs (`cl.simorg`, `cl.simvel`, ...).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SimState {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub punchangle: Vec3,
    pub viewheight: Vec3,
    /// Entity number of the ground, or -1.
    pub onground: i32,
    pub waterlevel: i32,
    pub usehull: i32,
    /// Standing on a moving entity (no error smoothing).
    pub moving: bool,
    pub viewmodel: i32,
    /// A prediction has run since the level started.
    pub valid: bool,
    /// `cl.idealpitch` from the ideal-pitch probe (kept when the probe aborts).
    pub idealpitch: f32,
    /// Not in the original: the seconds before the player may attack again as the newest
    /// command leaves them (`m_flNextAttack`, the held weapon's `m_flNextPrimaryAttack`), for a
    /// view model drawn in the engine's place to time its draw, reload or silencer change by.
    pub busy_for: f32,
    /// Not in the original: the weapon the newest command leaves held (`m_iId`, a switch it
    /// made already in), for a HUD that shows a switch at once.
    pub weapon: i32,
    /// Not in the original: the move type the newest command leaves (`MOVETYPE_FLY` on a
    /// ladder), for a view model drawn in the engine's place to sway by.
    pub movetype: i32,
    /// Not in the original: the jump stamina the newest command leaves (CS's `fuser2`, ms; a
    /// jump slows the ground and the next jump while some is left), for a plugin replaying a
    /// record to slow its moves by.
    pub stamina: f32,
}

/// A command slot as prediction sees it.
#[derive(Debug, Clone, Copy, Default)]
pub struct PredCmd {
    pub cmd: UserCmd,
    /// `(f32)realtime` when the command was built.
    pub senttime: f32,
    pub processedfuncs: bool,
    /// `frame_lerp` (written by `CL_EmitEntities`), `heldback` (not sent this frame) and
    /// `sendsize` (the move message size): read only by net_graph.
    pub frame_lerp: f32,
    pub heldback: bool,
    pub sendsize: i32,
    /// `cmd` as the server runs it ([`gs_protocol::clc::as_received`]), made with the command
    /// while `cl_predfix` is on; the prediction then runs this one.
    pub wire: UserCmd,
    /// `cl_predfix`: the weapon the server switches to ahead of this command on a `lastinv`
    /// sent with it; the prediction runs it as the command's `weaponselect`. Never sent.
    pub switch: u8,
}

/// Everything the prediction needs from the engine for one run.
pub struct PredictInput<'a> {
    pub frame: &'a Frame,
    pub entities: &'a Entities,
    pub model_names: &'a [Option<String>],
    pub studio_models: &'a [Option<Arc<StudioModel>>],
    pub movevars: &'a MoveVars,
    /// The `sv_airaccelerate` moved with ([`crate::Client::airaccelerate`]: the movevars' unless
    /// `cl_airaccelerate` says otherwise).
    pub airaccelerate: f32,
    pub maxclients: usize,
    pub playernum: usize,
    pub incoming_acknowledged: u32,
    pub outgoing_sequence: u32,
    /// `realtime`.
    pub realtime: f64,
    /// `host_frametime`.
    pub frametime: f64,
    /// `cl.time - ex_interp` for other players' positions.
    pub interp_time: f32,
    /// `cl.time` (locally predicted events are queued at it).
    pub cl_time: f64,
    /// `cl.event_precache` names.
    pub event_names: &'a [Option<String>],
    /// `cl.viewangles` (copied to `cl.simangles` when prediction starts).
    pub viewangles: Vec3,
    /// `cl_nosmooth`, `cl_smoothtime`, `cl_idealpitchscale`.
    pub no_smooth: bool,
    pub smooth_time: f32,
    pub ideal_pitch_scale: f32,
    /// `cl_solid_players`: `CL_SetSolidPlayers` returns at once when it is 0.
    pub solid_players: bool,
    /// `cl_predfix` (not in the original): the prediction runs what the server runs wherever
    /// the client can know it (docs/deviations.md "Prediction").
    pub exact: bool,
    /// The server's descriptions `cl_predfix` takes the wire's precision from.
    pub wire: WireDeltas<'a>,
    /// Brush models of `func_conveyor`s that push (`cl_predfix`'s `SV_CheckMovingGround`).
    pub conveyors: &'a [usize],
}

/// `clientdata_t`, `weapon_data_t` and `entity_state_player_t` as the server described them.
#[derive(Clone, Copy, Default)]
pub struct WireDeltas<'a> {
    pub clientdata: Option<&'a Delta>,
    pub weapon: Option<&'a Delta>,
    pub player: Option<&'a Delta>,
}

pub struct Prediction {
    pub world: Option<Arc<World>>,
    pub textures: TextureTypes,
    stuck: StuckState,
    states: Vec<LocalState>,
    /// The command each `states` slot holds the prediction of.
    state_seq: [Option<u32>; 64],
    predicted_origins: [Vec3; 64],
    pub sim: SimState,
    /// Not in the original: the player as the newest command run leaves them, [`Prediction::sim`]
    /// neither lerped toward now (past the newest command at a frame rate above the commands')
    /// nor smoothed after an error: what a plugin steering the player's moves goes by.
    pub newest: SimState,
    smooth_timer: f64,
    last_simorg: Vec3,
    /// The engine generator behind `pmove->RandomLong`.
    rng: EngineRng,
    /// `PM_PlaySound` requests from first-time command runs.
    pub sounds: Vec<PmSound>,
    /// `g_pred_onground`: ground entity after the last `CL_RunUsercmd`.
    pred_onground: i32,
    /// `pmove->usehull` after the last `CL_RunUsercmd` + `HUD_PostRunCmd` (a weapon's
    /// `EV_SetTraceHull` outlives the command); the ideal-pitch probe traces with it.
    pmove_usehull: i32,
    /// `pmove->physents` after `CL_PopPMStates`: world + solid entities, no players. Render-time
    /// traces (glow sprites, shadows) use this list.
    pub physents: Vec<Physent>,
    /// `cl_smoothtime` was at or below 0 during smoothing: `Cvar_DirectSet(cl_smoothtime, "0.1")`.
    pub smooth_time_reset: bool,
    /// `pfnWeaponAnim` calls of the client weapon code during the last prediction pass.
    pub weapon_anims: Vec<(i32, i32)>,
    /// The weapon code hid the view entity (resume zoom) during the last pass.
    pub hide_view_entity: bool,
    /// Events, weapon animations and sounds of first-time runs, for the demo writer.
    pub demo_log: Vec<PredRecord>,
    /// `pmove->movedir`: `CL_RunUsercmd` does not load it, so the global keeps the value of the
    /// last `PM_CheckWaterJump` for later commands (and repredictions).
    movedir: Vec3,
    /// `movedir` after each slot's command: the server keeps it per player (`v.movedir`), so
    /// `cl_predfix` starts a pass from the acknowledged command's.
    movedir_after: [Vec3; 64],
    /// `cl_predfix`: the server's hit slowdown modifier as the command being run starts, and
    /// after each slot's command (like `movedir`).
    modifier: f32,
    modifier_after: [f32; 64],
    /// `cl_predfix`: what [`Prediction::hit_slowdown`] knows across frames.
    slowdown: Slowdown,
    /// `cl_predfix`: the server's `PM_Duck` compares in x87 extended precision (a Linux game
    /// DLL, [`PlayerMove::duck_x87`]); [`Prediction::learn_duck_rule`] sets it.
    duck_x87: bool,
    /// `cl_predlog`'s writer while it is on.
    pub(crate) log: Option<PredLog>,
    /// The move trace of the command being run (kept only while logging).
    move_trace: Option<String>,
    /// The last run's simulated origin before error smoothing, and the share of the move the
    /// smoothing let through (1 without smoothing), for the log.
    last_raw_origin: Vec3,
    last_keep: f32,
}

impl Prediction {
    pub fn new(rng: EngineRng) -> Self {
        Self {
            world: None,
            textures: TextureTypes::default(),
            stuck: StuckState::default(),
            states: vec![LocalState::default(); 64],
            state_seq: [None; 64],
            predicted_origins: [[0.0; 3]; 64],
            sim: SimState { onground: -1, ..SimState::default() },
            newest: SimState { onground: -1, ..SimState::default() },
            smooth_timer: 0.0,
            last_simorg: [0.0; 3],
            rng,
            sounds: Vec::new(),
            pred_onground: -1,
            pmove_usehull: 0,
            physents: Vec::new(),
            smooth_time_reset: false,
            weapon_anims: Vec::new(),
            hide_view_entity: false,
            demo_log: Vec::new(),
            movedir: [0.0; 3],
            movedir_after: [[0.0; 3]; 64],
            modifier: 1.0,
            modifier_after: [1.0; 64],
            slowdown: Slowdown { seed: 1.0, ..Slowdown::default() },
            duck_x87: true,
            log: None,
            move_trace: None,
            last_raw_origin: [0.0; 3],
            last_keep: 1.0,
        }
    }
}

fn brush_index(name: Option<&str>) -> Option<usize> {
    name?.strip_prefix('*')?.parse().ok()
}

/// `CL_AddStateToEntlist` for movement: the physent of a packet entity. BSP solids use the
/// brush; BBOX solids carry the studio model only when it traces hitboxes; other solids of a
/// studio model carry it, of a brush model use the brush.
fn physent_for(state: &EntityState, brush: Option<usize>, studio: Option<&Arc<StudioModel>>) -> Physent {
    let solid = i32::from(state.solid());
    let studio_phys = |m: &Arc<StudioModel>| StudioPhys { model: Arc::clone(m), frame: state.frame(), sequence: state.sequence(), controller: state.controller(), blending: state.blending() };
    let (model, studiomodel) = match solid {
        SOLID_BSP => (brush, None),
        SOLID_BBOX => (None, studio.filter(|m| m.flags & gs_pmove::studio_hull::STUDIO_TRACE_HITBOX != 0).map(studio_phys)),
        _ => match studio {
            Some(m) => (None, Some(studio_phys(m))),
            None => (brush, None),
        },
    };
    Physent {
        player: 0,
        origin: state.origin(),
        model,
        studiomodel,
        mins: state.mins(),
        maxs: state.maxs(),
        info: state.number(),
        angles: state.angles(),
        solid,
        skin: i32::from(state.skin()),
        rendermode: state.rendermode(),
        movetype: state.movetype(),
        team: state.team(),
        classnumber: state.playerclass(),
    }
}

impl Prediction {
    /// Forget the level (disconnect); the materials table and the engine RNG stay.
    pub fn reset(&mut self) {
        let textures = std::mem::take(&mut self.textures);
        *self = Self { textures, ..Self::new(self.rng.clone()) };
    }

    /// `CL_SetSolidEntities`: world + solid packet entities, ladders into `moveents`.
    fn solid_entities(input: &PredictInput) -> (Vec<Physent>, Vec<Physent>) {
        let mut physents = vec![Physent { model: Some(0), solid: SOLID_BSP, ..Physent::default() }];
        let mut moveents = Vec::new();
        for state in &input.frame.entities {
            let number = state.number();
            if (1..=input.maxclients as i32).contains(&number) || state.modelindex() == 0 {
                continue;
            }
            let Ok(mi) = usize::try_from(state.modelindex()) else { continue };
            let Some(name) = input.model_names.get(mi).and_then(|n| n.as_deref()) else { continue };
            if state.owner() != 0 && state.owner() - 1 == input.playernum as i32 {
                continue;
            }
            let solid = i32::from(state.solid());
            let skin = i32::from(state.skin());
            if solid == 1 || (solid == 0 && skin >= -1) {
                continue;
            }
            let (mins, maxs) = (state.mins(), state.maxs());
            if mins[2] == 0.0 && maxs[2] == 1.0 {
                continue;
            }
            if length([maxs[0] - mins[0], maxs[1] - mins[1], maxs[2] - mins[2]]) == 0.0 {
                continue;
            }
            let brush = brush_index(Some(name)).filter(|&b| b != 0);
            let studio = input.studio_models.get(mi).and_then(Option::as_ref);
            if brush.is_none() && studio.is_none() {
                continue;
            }
            let pe = physent_for(state, brush, studio);
            if solid == 0 && skin == CONTENTS_LADDER {
                if moveents.len() < 64 {
                    moveents.push(pe);
                } else {
                    gs_common::conprint::dprintf("CL_SetSolidEntities:  pmove->nummoveent >= MAX_MOVEENTS\n");
                }
            } else if physents.len() < 600 {
                physents.push(pe);
            } else {
                gs_common::conprint::dprintf("CL_SetSolidEntities:  pmove->numphysent >= MAX_PHYSENTS\n");
            }
        }
        (physents, moveents)
    }

    /// `CL_SetUpPlayerPrediction` + `CL_SetSolidPlayers(playernum)`: other players as boxes at
    /// their interpolated positions.
    fn solid_players(input: &PredictInput, physents: &mut Vec<Physent>) {
        for state in &input.frame.entities {
            let number = state.number();
            let Ok(j) = usize::try_from(number - 1) else { continue };
            if j >= input.maxclients || j == input.playernum || state.modelindex() == 0 {
                continue;
            }
            if state.effects() & EF_NODRAW != 0 && j == input.playernum {
                continue;
            }
            let solid = i32::from(state.solid());
            if solid == 0 {
                continue;
            }
            let (origin, angles) = input
                .entities
                .player_position(number as usize, input.interp_time)
                .unwrap_or((state.origin(), state.angles()));
            let hull = usize::try_from(state.usehull()).ok().filter(|&h| h < 4).unwrap_or(0);
            physents.push(Physent {
                player: 1,
                origin,
                model: None,
                studiomodel: None,
                mins: PLAYER_MINS[hull],
                maxs: PLAYER_MAXS[hull],
                info: number,
                angles,
                solid,
                skin: 0,
                rendermode: state.rendermode(),
                movetype: state.movetype(),
                team: state.team(),
                classnumber: state.playerclass(),
            });
        }
    }

    /// The prediction start state for a received frame (`HUD_TxferLocalOverrides`,
    /// `HUD_ProcessPlayerState`, `HUD_TxferPredictionData`). With `cl_predfix`, each float the
    /// server sent that the prediction of the acknowledged command matches to the wire's
    /// precision starts at the prediction's own value ([`Delta::refine`]).
    fn seed(&self, input: &PredictInput) -> LocalState {
        let slot = (input.incoming_acknowledged & UPDATE_MASK) as usize;
        let ours = &self.states[slot];
        let refine = input.exact && self.state_seq[slot] == Some(input.incoming_acknowledged);
        let wire = if refine { input.wire } else { WireDeltas::default() };
        let refined_cd;
        let cd = match wire.clientdata {
            Some(delta) => {
                let mut theirs = input.frame.clientdata.clone();
                ours.clientdata_floats(&mut theirs);
                let mut cd = input.frame.clientdata.clone();
                delta.refine(cd.bytes_mut(), theirs.bytes());
                refined_cd = cd;
                &refined_cd
            }
            None => &input.frame.clientdata,
        };
        let client = ClientFields::from_clientdata(cd);
        let predicted = ours.player;
        let player = input
            .frame
            .entities
            .iter()
            .find(|s| s.number() == input.playernum as i32 + 1)
            .map(|s| {
                let refined;
                let s = match wire.player {
                    Some(delta) => {
                        let mut theirs = s.clone();
                        ours.player_floats(&mut theirs);
                        let mut state = s.clone();
                        delta.refine(state.bytes_mut(), theirs.bytes());
                        refined = state;
                        &refined
                    }
                    None => s,
                };
                PlayerFields {
                    number: s.number(),
                    origin: cd.origin(),
                    angles: s.angles(),
                    basevelocity: s.basevelocity(),
                    friction: s.friction(),
                    gravity: s.gravity(),
                    usehull: s.usehull(),
                    oldbuttons: predicted.oldbuttons,
                    movetype: s.movetype(),
                    effects: s.effects(),
                    step_left: predicted.step_left,
                    fall_velocity: predicted.fall_velocity,
                }
            })
            .unwrap_or(PlayerFields { number: input.playernum as i32 + 1, origin: cd.origin(), ..predicted });
        let mut weapons = [WeaponFields::default(); PREDICTED_WEAPONS];
        for (i, (w, d)) in weapons.iter_mut().zip(&input.frame.weapondata).enumerate() {
            *w = match wire.weapon {
                // Slots the packet did not carry are the prediction's already (transfer_weapons).
                Some(delta) if input.frame.weapondata_sent & (1 << i) != 0 => {
                    let mut data = d.clone();
                    delta.refine(data.bytes_mut(), ours.weapons[i].to_data().bytes());
                    WeaponFields::from_data(&data)
                }
                _ => WeaponFields::from_data(d),
            };
        }
        LocalState { player, client, weapons }
    }

    /// `HUD_TxferPredictionData` for the weapon slots: a slot the server did not send in this
    /// packet keeps the value predicted after the newly acknowledged command, not the delta base.
    pub fn transfer_weapons(&self, frame: &mut Frame, incoming_acknowledged: u32) {
        if !self.sim.valid {
            return;
        }
        let predicted = &self.states[(incoming_acknowledged & UPDATE_MASK) as usize].weapons;
        for (i, (slot, w)) in frame.weapondata.iter_mut().zip(predicted).enumerate() {
            if frame.weapondata_sent & (1 << i) == 0 {
                *slot = w.to_data();
            }
        }
    }

    /// `CL_CheckPredictionError`: how far the server put us from where we predicted. Returns the
    /// error for `cl_showerror`'s print when it is above 0.5 units. The original stores the
    /// server's origin at the parse index, not the acknowledged command's: when two packets
    /// arrive in one frame and the first one's parse index is the second one's command slot, the
    /// second compares the server against the server a command earlier, an error that never
    /// was, which still sets off the smoothing. `cl_predfix` (`exact`) stores it at the
    /// acknowledged command's slot, as Quake 2 does.
    pub fn check_error(&mut self, frame: &Frame, incoming_acknowledged: u32, parsecount: u32, maxclients: usize, smooth_time: f32, exact: bool) -> Option<f32> {
        let server = frame.clientdata.origin();
        let predicted = self.predicted_origins[(incoming_acknowledged & UPDATE_MASK) as usize];
        let err = [server[0] - predicted[0], server[1] - predicted[1], server[2] - predicted[2]];
        let len = length(err);
        if len > 64.0 {
            return None;
        }
        let store = if exact { incoming_acknowledged } else { parsecount };
        self.predicted_origins[(store & UPDATE_MASK) as usize] = server;
        if len > 0.25 && maxclients != 1 {
            self.smooth_timer = f64::from(smooth_time);
        }
        (len > 0.5).then_some(len)
    }

    /// `cl_predlog`'s check of a packet's acknowledged command (before `check_error` stores the
    /// server origin at the parse slot). With the server's `clientdata_t` description it also
    /// compares at the wire's precision.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn log_check(&mut self, now: f64, phase: &str, frame: &Frame, seq: u32, ack: u32, outgoing: u32, playernum: usize, clientdata: Option<&Delta>) {
        let Some(log) = self.log.as_mut() else { return };
        let ent = frame.entities.iter().find(|s| s.number() == playernum as i32 + 1);
        let server = ServerState {
            client: ClientFields::from_clientdata(&frame.clientdata),
            usehull: ent.map(|s| s.usehull()),
            basevelocity: ent.map(|s| s.basevelocity()),
            friction: ent.map(|s| s.friction()),
            gravity: ent.map(|s| s.gravity()),
            movetype: ent.map(|s| s.movetype()),
            time: frame.time,
        };
        let slot = (ack & UPDATE_MASK) as usize;
        let predicted = &self.states[slot];
        // The prediction as the wire would carry it: the origin's distance from the server's,
        // and the floats that differ.
        let wire = clientdata.map(|delta| {
            let mut ours = frame.clientdata.clone();
            predicted.clientdata_floats(&mut ours);
            let mismatches = delta.mismatches(frame.clientdata.bytes(), ours.bytes()).join(" ");
            delta.quantize(ours.bytes_mut());
            let (s, q) = (frame.clientdata.origin(), ours.origin());
            (length([s[0] - q[0], s[1] - q[1], s[2] - q[2]]), mismatches)
        });
        log.check(now, phase, seq, ack, outgoing, &server, predicted, self.predicted_origins[slot], wire);
    }

    /// `cl_predlog`'s frame line: the simulated origin, its smoothing and the view origin.
    pub(crate) fn log_view(&mut self, now: f64, frametime: f64, vieworg: Vec3) {
        let Some(log) = self.log.as_mut() else { return };
        log.view(now, frametime, self.sim.origin, self.last_raw_origin, self.last_keep, self.sim.onground, self.sim.viewheight[2], vieworg);
    }

    /// `CL_PredictMove(repredicting)`; each command runs `HUD_PostRunCmd` through `post`, whose
    /// locally played events go to `events`.
    pub fn predict(&mut self, input: &PredictInput, commands: &mut [PredCmd; 64], repredicting: bool, events: &mut EventQueue, post: &mut dyn PostRunCmd) {
        let Some(world) = self.world.clone() else { return };
        let (ack, outgoing) = (input.incoming_acknowledged, input.outgoing_sequence);
        if !input.frame.valid || outgoing.wrapping_sub(ack).wrapping_add(1) >= 63 {
            return;
        }
        let rt = input.realtime as f32;
        let mut from = self.seed(input);
        log::trace!(
            "predict ack {ack} outgoing {outgoing} redo {repredicting}: seed origin {:?} vel {:?} friction {} gravity {} movetype {} hull {} maxspeed {} flags {:#x}",
            from.player.origin,
            from.client.velocity,
            from.player.friction,
            from.player.gravity,
            from.player.movetype,
            from.player.usehull,
            from.client.maxspeed,
            from.client.flags
        );
        let mut fromcmd = commands[(ack & UPDATE_MASK) as usize];
        let mut time = input.frame.time;
        // cl_predfix: SV_ParseMove runs a frozen player's commands without time, moves, buttons
        // or impulse (as far as the client knows, the player stays as the server last sent).
        let frozen = input.exact && from.client.flags & FL_FROZEN != 0;
        let ack_slot = (ack & UPDATE_MASK) as usize;
        if input.exact && self.state_seq[ack_slot] == Some(ack) {
            self.movedir = self.movedir_after[ack_slot];
        }
        let (mut physents, moveents) = Self::solid_entities(input);
        self.physents = physents.clone();
        if input.solid_players {
            Self::solid_players(input, &mut physents);
        }
        if input.exact {
            self.learn_duck_rule(input.realtime, ack, &from, commands, frozen);
            self.modifier = self.hit_slowdown(&world, &physents, &moveents, input, &from, commands, frozen, &*post);
        }
        let mut pass = Pass { world: &world, physents: &physents, moveents: &moveents, input, events, post, spectator: false, jump: None };
        let stop = u32::from(!repredicting);
        let mut to = from;
        let mut tocmd = fromcmd;
        let mut ran = false;
        let mut i = 1u32;
        while i < 63 {
            if ack.wrapping_add(i) >= outgoing.wrapping_add(stop) {
                break;
            }
            let slot = (ack.wrapping_add(i) & UPDATE_MASK) as usize;
            let runfuncs = !repredicting && !commands[slot].processedfuncs;
            let cmd = pass_cmd(&commands[slot], input.exact, frozen);
            self.move_trace = self.log.as_mut().map(|l| l.take_trace(slot));
            to = self.run_usercmd(&mut pass, from, &cmd, runfuncs, &mut time, ack.wrapping_add(i));
            if let (Some(log), Some(trace)) = (self.log.as_mut(), self.move_trace.take()) {
                log.store_move(slot, ack.wrapping_add(i), &cmd, trace);
                if runfuncs {
                    log.cmd(input.realtime, ack.wrapping_add(i), &cmd, &from, &to);
                }
            }
            commands[slot].processedfuncs = true;
            tocmd = commands[slot];
            ran = true;
            self.states[slot] = to;
            self.state_seq[slot] = Some(ack.wrapping_add(i));
            self.movedir_after[slot] = self.movedir;
            self.modifier_after[slot] = self.modifier;
            self.predicted_origins[slot] = to.player.origin;
            // Up to the command just made (its senttime is now).
            if commands[slot].senttime >= rt {
                break;
            }
            from = to;
            fromcmd = commands[slot];
            i += 1;
        }
        if i >= 63 {
            return;
        }
        if !ran {
            if !repredicting {
                return;
            }
            to = from;
            tocmd = fromcmd;
        }
        // The view lerps between the last two commands by now's place between their times.
        let f = if tocmd.senttime == fromcmd.senttime {
            0.0
        } else {
            f64::from((rt - fromcmd.senttime) / (tocmd.senttime - fromcmd.senttime)).max(0.0) as f32
        };
        let lerp = |a: Vec3, b: Vec3| [0, 1, 2].map(|k| (b[k] - a[k]) * f + a[k]);
        let teleported = (0..3).any(|k| f64::from(to.player.origin[k] - from.player.origin[k]).abs() > 128.0);
        let sim = &mut self.sim;
        if teleported {
            sim.velocity = to.client.velocity;
            sim.origin = to.player.origin;
            sim.punchangle = to.client.punchangle;
            sim.viewheight = to.client.view_ofs;
        } else {
            sim.origin = lerp(from.player.origin, to.player.origin);
            sim.velocity = lerp(from.client.velocity, to.client.velocity);
            sim.punchangle = lerp(from.client.punchangle, to.client.punchangle);
            sim.viewheight = if from.player.usehull == to.player.usehull {
                lerp(from.client.view_ofs, to.client.view_ofs)
            } else {
                to.client.view_ofs
            };
        }
        sim.waterlevel = to.client.waterlevel;
        sim.usehull = to.player.usehull;
        sim.movetype = to.player.movetype;
        sim.viewmodel = to.client.viewmodel;
        let held = usize::try_from(to.client.m_id).ok().and_then(|i| to.weapons.get(i)).map_or(0.0, |w| w.next_primary_attack);
        sim.busy_for = to.client.next_attack.max(held).max(0.0);
        sim.weapon = to.client.m_id;
        sim.stamina = to.client.fuser[1];
        sim.onground = if to.client.flags & FL_ONGROUND != 0 { self.pred_onground } else { -1 };
        sim.moving = false;
        sim.valid = true;
        if sim.onground > 0
            && let Some(ent) = input.entities.get(sim.onground as usize)
        {
            let (c, p) = (ent.curstate.origin(), ent.prevstate.origin());
            if length([c[0] - p[0], c[1] - p[1], 0.0]) > 0.0 {
                sim.moving = true;
                self.smooth_timer = 0.0;
            }
        }
        self.newest = SimState { origin: to.player.origin, velocity: to.client.velocity, punchangle: to.client.punchangle, viewheight: to.client.view_ofs, ..*sim };
        // Error smoothing; a cl_smoothtime at or below 0 is put back to 0.1.
        let raw = sim.origin;
        let mut keep_share = 1.0f32;
        if self.smooth_timer > 0.0 && !input.no_smooth && input.smooth_time != 0.0 {
            if !repredicting {
                self.smooth_timer -= input.frametime;
            }
            let mut smooth_time = f64::from(input.smooth_time);
            if smooth_time <= 0.0 {
                self.smooth_time_reset = true;
                smooth_time = 0.1;
            }
            self.smooth_timer = self.smooth_timer.clamp(0.0, smooth_time);
            let frac = (self.smooth_timer / smooth_time) as f32;
            let keep = (1.0 - f64::from(frac)) as f32;
            keep_share = keep;
            let last = self.last_simorg;
            sim.origin = [0, 1, 2].map(|k| last[k] + (sim.origin[k] - last[k]) * keep);
        }
        self.last_simorg = sim.origin;
        self.last_raw_origin = raw;
        self.last_keep = keep_share;
        // The probe runs after CL_PopPMStates: world and solid entities, without the players
        // CL_SetSolidPlayers appended.
        if sim.onground != -1 {
            let without_players = physents.len().min(self.physents.len());
            self.ideal_pitch(&world, &physents[..without_players], input.viewangles[1], input.ideal_pitch_scale);
        }
    }

    /// `CL_PredictMove`'s ideal-pitch probe (QuakeWorld's `V_SetIdealPitch`): six traces down
    /// from points ahead along the view yaw; a constant step between them gives
    /// `cl.idealpitch = -step * cl_idealpitchscale`, level ground 0; anything else keeps it.
    fn ideal_pitch(&mut self, world: &World, physents: &[Physent], yaw: f32, scale: f32) {
        let sim = self.sim;
        let ang = ((f64::from(yaw) * std::f64::consts::PI + f64::from(yaw) * std::f64::consts::PI) / 360.0) as f32;
        let (sinval, cosval) = (f64::from(ang).sin() as f32, f64::from(ang).cos() as f32);
        let mut z = [0.0f32; 6];
        for (i, zi) in z.iter_mut().enumerate() {
            let n = (i + 3) as f32;
            let top = [sim.origin[0] + cosval * n * 12.0, sim.origin[1] + sinval * n * 12.0, sim.origin[2] + sim.viewheight[2]];
            let bottom = [top[0], top[1], top[2] - 160.0];
            let tr = gs_pmove::trace::player_trace(world, physents, self.pmove_usehull, top, bottom, 2, -1);
            if tr.allsolid || tr.fraction == 1.0 {
                return;
            }
            *zi = top[2] + (bottom[2] - top[2]) * tr.fraction;
        }
        let (mut dir, mut steps) = (0i32, 0);
        for j in 0..5 {
            let step = (z[j + 1] - z[j]) as i32;
            if step == 0 {
                continue;
            }
            if dir != 0 && step != dir {
                return;
            }
            steps += 1;
            dir = step;
        }
        if dir == 0 {
            self.sim.idealpitch = 0.0;
        } else if steps >= 2 {
            self.sim.idealpitch = -(dir as f32) * scale;
        }
    }

    /// `CL_MoveSpectatorCamera`: the HLTV spectator's own pmove (`pmove->spectator`, players
    /// as physents) on `state` with this frame's `cl.cmd`, seeded `(u32)(i64)(cl.time*100)`;
    /// `jump` is the HUD's `iJumpSpectator` snap, taken when roaming consumes it. The result
    /// becomes `cl.simorg` & co.
    pub fn move_spectator(
        &mut self,
        input: &PredictInput,
        state: &mut LocalState,
        cmd: &UserCmd,
        jump: &mut Option<([f32; 3], [f32; 3])>,
        events: &mut EventQueue,
        post: &mut dyn PostRunCmd,
    ) {
        let Some(world) = self.world.clone() else { return };
        let (mut physents, moveents) = Self::solid_entities(input);
        // CL_Move's CL_SetSolidEntities runs every frame, HLTV included.
        self.physents = physents.clone();
        if input.solid_players {
            Self::solid_players(input, &mut physents);
        }
        let mut time = input.cl_time;
        let seed = (input.cl_time * 100.0) as i64 as u32;
        let mut pass = Pass { world: &world, physents: &physents, moveents: &moveents, input, events, post, spectator: true, jump: jump.take() };
        *state = self.run_usercmd(&mut pass, *state, cmd, true, &mut time, seed);
        *jump = pass.jump.take();
        self.sim.velocity = state.client.velocity;
        self.sim.origin = state.player.origin;
        self.sim.punchangle = state.client.punchangle;
        self.sim.viewheight = state.client.view_ofs;
        self.sim.valid = true;
    }

    /// `CL_RunUsercmd`: one command through `PM_Move` and `HUD_PostRunCmd`, split when longer
    /// than 50 ms (both halves with the same seed).
    fn run_usercmd(&mut self, pass: &mut Pass, from: LocalState, cmd: &UserCmd, runfuncs: bool, time: &mut f64, seed: u32) -> LocalState {
        if f64::from(cmd.msec) > 50.0 {
            let mut split = *cmd;
            split.msec = (f64::from(cmd.msec) * 0.5) as u8;
            let mid = self.run_usercmd(pass, from, &split, runfuncs, time, seed);
            split.impulse = 0;
            split.weaponselect = 0;
            return self.run_usercmd(pass, mid, &split, runfuncs, time, seed);
        }
        let (world, physents, moveents, input) = (pass.world, pass.physents, pass.moveents, pass.input);
        let (mut ps, mut cd) = (from.player, from.client);
        if input.exact {
            Self::check_moving_ground(world, physents, input.conveyors, &mut ps, &mut cd, cmd.msec);
            Self::slow_down(&mut cd, &mut self.modifier);
            if let Some(speed) = pass.post.switch_maxspeed(&from, cmd) {
                cd.maxspeed = speed;
            }
        }
        let mut pm = self.player_move(input, physents, moveents, &ps, &cd, cmd, *time, runfuncs, self.movedir, pass.spectator);
        pm.jump_spectator = pass.jump.take();
        pm.log = self.move_trace.take();
        let rng = self.rng.clone();
        let mut random = |lo: i32, hi: i32| rng.long(lo, hi);
        let mut ctx = PmContext {
            world,
            textures: &self.textures,
            stuck: &mut self.stuck,
            random: &mut random,
            float_time: input.realtime,
            sounds: Vec::new(),
        };
        pm_move(&mut pm, &mut ctx, false);
        self.movedir = pm.movedir;
        self.move_trace = pm.log.take();
        pass.jump = pm.jump_spectator.take();
        let sounds = std::mem::take(&mut ctx.sounds);
        if runfuncs {
            self.demo_log.extend(sounds.iter().cloned().map(PredRecord::Sound));
            self.sounds.extend(sounds);
        }
        // g_pred_onground: entity number of the ground physent.
        self.pred_onground = if pm.onground > 0 { pm.physents.get(pm.onground as usize).map_or(-1, |pe| pe.info) } else { pm.onground };
        let mut to = from;
        Self::write_back(&mut to, &pm);
        // ClientDLL_PostRunCmd with the command's start time, then the clock advances.
        let mut env = WeaponEnv {
            world,
            physents,
            events: &mut *pass.events,
            model_names: input.model_names,
            event_names: input.event_names,
            cl_time: input.cl_time,
            playernum: input.playernum,
            velocity: self.sim.velocity,
            usehull: self.sim.usehull,
            weapon_anims: &mut self.weapon_anims,
            hide_view: &mut self.hide_view_entity,
            demo_log: &mut self.demo_log,
            trace_hull: None,
            exact: input.exact,
        };
        pass.post.post_run_cmd(&mut env, &from, &mut to, cmd, runfuncs, *time, seed);
        self.pmove_usehull = env.trace_hull.unwrap_or(pm.usehull);
        *time += f64::from(cmd.msec) / 1000.0;
        to
    }

    /// `CL_RunUsercmd`'s `pmove` for one command from `ps`/`cd` (the camera jump and the log
    /// are the caller's).
    #[allow(clippy::too_many_arguments)]
    fn player_move(&self, input: &PredictInput, physents: &[Physent], moveents: &[Physent], ps: &PlayerFields, cd: &ClientFields, cmd: &UserCmd, time: f64, runfuncs: bool, movedir: Vec3, spectator: bool) -> PlayerMove {
        PlayerMove {
            player_index: ps.number - 1,
            server: false,
            multiplayer: input.maxclients > 1,
            time: (time * 1000.0) as f32,
            frametime: (f64::from(cmd.msec) / 1000.0) as f32,
            origin: ps.origin,
            angles: ps.angles,
            oldangles: ps.angles,
            velocity: cd.velocity,
            basevelocity: ps.basevelocity,
            view_ofs: cd.view_ofs,
            duck_time: cd.duck_time as f32,
            duck_x87: input.exact && self.duck_x87,
            in_duck: cd.in_duck,
            time_step_sound: cd.time_step_sound,
            step_left: ps.step_left,
            fall_velocity: ps.fall_velocity,
            punchangle: cd.punchangle,
            swim_time: cd.swim_time as f32,
            effects: ps.effects,
            flags: cd.flags,
            usehull: ps.usehull,
            gravity: ps.gravity,
            friction: ps.friction,
            oldbuttons: ps.oldbuttons,
            waterjumptime: cd.waterjumptime as f32,
            dead: !spectator && cd.health <= 0.0,
            deadflag: cd.deadflag,
            spectator: i32::from(spectator),
            movetype: ps.movetype,
            onground: cd.flags & FL_ONGROUND,
            waterlevel: cd.waterlevel,
            watertype: cd.watertype,
            maxspeed: input.movevars.maxspeed,
            clientmaxspeed: cd.maxspeed,
            iuser: cd.iuser,
            fuser: cd.fuser,
            vuser: cd.vuser,
            physents: physents.to_vec(),
            moveents: moveents.to_vec(),
            cmd: *cmd,
            movevars: MoveVars { airaccelerate: input.airaccelerate, ..input.movevars.clone() },
            runfuncs,
            movedir,
            ..PlayerMove::default()
        }
    }

    /// `CL_RunUsercmd`'s write-back of `pm` into `to` (a copy of the command's start state).
    fn write_back(to: &mut LocalState, pm: &PlayerMove) {
        let c = &mut to.client;
        c.flags = pm.flags;
        c.in_duck = pm.in_duck;
        c.time_step_sound = pm.time_step_sound;
        c.duck_time = pm.duck_time as i32;
        c.swim_time = pm.swim_time as i32;
        c.waterjumptime = pm.waterjumptime as i32;
        c.waterlevel = pm.waterlevel;
        c.watertype = pm.watertype;
        c.maxspeed = pm.clientmaxspeed;
        c.deadflag = pm.deadflag;
        c.velocity = pm.velocity;
        c.view_ofs = pm.view_ofs;
        c.punchangle = pm.punchangle;
        c.iuser = pm.iuser;
        c.fuser = pm.fuser;
        c.vuser = pm.vuser;
        let p = &mut to.player;
        p.origin = pm.origin;
        p.basevelocity = pm.basevelocity;
        p.oldbuttons = i32::from(pm.cmd.buttons);
        p.friction = pm.friction;
        p.movetype = pm.movetype;
        p.effects = pm.effects;
        p.usehull = pm.usehull;
        p.step_left = pm.step_left;
        p.fall_velocity = pm.fall_velocity;
    }

    /// `cl_predfix`: the slowdown after a hit, as `CBasePlayer::PreThink` (cs.so) applies it
    /// before each command's move. On the ground, while `m_flVelocityModifier` is below 1, it
    /// grows by 0.01 and scales the velocity; it stops at 1.
    fn slow_down(cd: &mut ClientFields, modifier: &mut f32) {
        if cd.flags & FL_ONGROUND == 0 {
            return;
        }
        if *modifier < 1.0 {
            *modifier = (f64::from(*modifier) + 0.01) as f32;
            for v in &mut cd.velocity {
                *v *= *modifier;
            }
        }
        if *modifier > 1.0 {
            *modifier = 1.0;
        }
    }

    /// `cl_predfix`: which compare the server's `PM_Duck` makes ([`PlayerMove::duck_x87`]),
    /// seen when the acknowledged command held `IN_DUCK` and left `flDuckTime` at exactly 600:
    /// the two compares part there, so where the server's ducking and the prediction's differ,
    /// the server's tells. Linux builds (most servers) until one shows.
    fn learn_duck_rule(&mut self, now: f64, ack: u32, seed: &LocalState, commands: &[PredCmd; 64], frozen: bool) {
        let slot = (ack & UPDATE_MASK) as usize;
        let s = &seed.client;
        if self.state_seq[slot] != Some(ack) || s.duck_time != 600 || s.health <= 0.0 || pass_cmd(&commands[slot], true, frozen).buttons & IN_DUCK == 0 {
            return;
        }
        let ducked = |c: &ClientFields| c.flags & FL_DUCKING != 0 && !c.in_duck;
        let server = ducked(s);
        let x87 = !server;
        if server != ducked(&self.states[slot].client) && self.duck_x87 != x87 {
            self.duck_x87 = x87;
            if let Some(log) = self.log.as_mut() {
                log.note(now, &format!("DUCK: the server finishes {}", if x87 { "below flDuckTime 600 (x87)" } else { "at flDuckTime 600 (double)" }));
            }
        }
    }

    /// `cl_predfix`: the server's slowdown modifier after the acknowledged command, worked out
    /// once a received frame. The server never sends it. A frame whose health is below the
    /// last frame's had a hit since: `CBasePlayer::TakeDamage` set the modifier to 0.5, or to
    /// 0.65 with a knock of 170 units/s away from the shooter (rifles, snipers, Deagle and M3
    /// at under 300 units/s, not ducked, not in a leg). Each place the hit can have fallen
    /// among the commands since the last frame (none when the frame acknowledges no new one),
    /// with either outcome, and no hit at all, is run from the last frame's start state; the
    /// knock's direction is the one that brings its run nearest the server's state
    /// ([`Runs::fit_knock`]). The run ending nearest sets the modifier. The values the
    /// runs that end as near (all of them when none fits) stay candidates, run the same way
    /// against each later frame until one is left: in the air the modifier does nothing, so
    /// only the landing tells them apart. Health rising is a spawn (`CBasePlayer::Spawn`: 1).
    #[allow(clippy::too_many_arguments)]
    fn hit_slowdown(&mut self, world: &World, physents: &[Physent], moveents: &[Physent], input: &PredictInput, seed: &LocalState, commands: &[PredCmd; 64], frozen: bool, post: &dyn PostRunCmd) -> f32 {
        let ack = input.incoming_acknowledged;
        let key = (ack, input.frame.time.to_bits());
        if self.slowdown.frame == Some(key) {
            return self.slowdown.seed;
        }
        let cd = &input.frame.clientdata;
        let health = cd.health();
        let server = (cd.origin(), cd.velocity());
        let slot = (ack & UPDATE_MASK) as usize;
        let mut modifier = if self.state_seq[slot] == Some(ack) { self.modifier_after[slot] } else { self.slowdown.seed };
        let pending = std::mem::take(&mut self.slowdown.pending);
        let mut next = Vec::new();
        let mut note = None;
        if let Some(last) = self.slowdown.last.take().filter(|l| ack.wrapping_sub(l.ack) < 63) {
            let cmds: Vec<UserCmd> =
                (1..=ack.wrapping_sub(last.ack)).map(|i| pass_cmd(&commands[(last.ack.wrapping_add(i) & UPDATE_MASK) as usize], true, frozen)).collect();
            let runs = Runs { prediction: self, world, physents, moveents, input, post, last: &last, cmds: &cmds, server };
            let mut base = last.modifier;
            if health >= last.health && !pending.is_empty() {
                let ends: Vec<(f32, (f32, f32))> = pending.iter().map(|&c| (c, runs.miss(c, None))).collect();
                if let Some(&(start, (err, end))) = ends.iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)) {
                    // The candidates: the one this frame bears out best, and those it cannot
                    // tell from it yet.
                    base = start;
                    modifier = end;
                    let left = slowdown_survivors(ends.iter().map(|r| r.1), err);
                    note = Some(format!("SLOWDOWN check: {start:.3} of {pending:?} -> {end:.3} (err {err:.5}), left {left:?}"));
                    if left.len() > 1 {
                        next = left;
                    }
                }
            }
            if health > last.health {
                modifier = 1.0;
                next.clear();
            } else if health < last.health {
                let mut ends: Vec<(Option<Hit>, (f32, f32))> = Vec::new();
                for at in (0..=cmds.len()).rev() {
                    let slow = Hit { at, modifier: 0.5, knock: [0.0; 3] };
                    ends.push((Some(slow), runs.miss(base, Some(slow))));
                    let (knock, end) = runs.fit_knock(base, at);
                    ends.push((Some(knock), end));
                }
                ends.push((None, runs.miss(base, None)));
                if let Some(&(hit, (err, end))) = ends.iter().min_by(|a, b| a.1.0.total_cmp(&b.1.0)) {
                    modifier = end;
                    let outcomes = ends.iter().map(|r| r.1);
                    let candidates = if err <= SLOWDOWN_TIE { slowdown_survivors(outcomes, err) } else { slowdown_survivors(outcomes, f32::INFINITY) };
                    note = Some(format!("SLOWDOWN hit: health {} -> {health}, {hit:?} of {} commands -> {end:.3} (err {err:.5}), left {candidates:?}", last.health, cmds.len()));
                    next = if candidates.len() > 1 { candidates } else { Vec::new() };
                }
            }
        }
        if let (Some(log), Some(text)) = (self.log.as_mut(), note) {
            log.note(input.realtime, &text);
        }
        self.slowdown.pending = next;
        self.slowdown.last = Some(SlowdownFrame { ack, state: *seed, health, modifier, movedir: self.movedir });
        self.slowdown.frame = Some(key);
        self.slowdown.seed = modifier;
        modifier
    }

    /// One command of a [`Prediction::hit_slowdown`] run: the movement `run_usercmd` makes of
    /// it, without the weapon code, sounds, log or the pass's state.
    #[allow(clippy::too_many_arguments)]
    fn probe(&self, world: &World, physents: &[Physent], moveents: &[Physent], input: &PredictInput, post: &dyn PostRunCmd, from: &LocalState, cmd: &UserCmd, modifier: &mut f32, movedir: &mut Vec3, stuck: &mut StuckState) -> LocalState {
        if f64::from(cmd.msec) > 50.0 {
            let mut split = *cmd;
            split.msec = (f64::from(cmd.msec) * 0.5) as u8;
            let mid = self.probe(world, physents, moveents, input, post, from, &split, modifier, movedir, stuck);
            split.impulse = 0;
            split.weaponselect = 0;
            return self.probe(world, physents, moveents, input, post, &mid, &split, modifier, movedir, stuck);
        }
        let (mut ps, mut cd) = (from.player, from.client);
        Self::check_moving_ground(world, physents, input.conveyors, &mut ps, &mut cd, cmd.msec);
        Self::slow_down(&mut cd, modifier);
        if let Some(speed) = post.switch_maxspeed(from, cmd) {
            cd.maxspeed = speed;
        }
        let mut pm = self.player_move(input, physents, moveents, &ps, &cd, cmd, 0.0, false, *movedir, false);
        let mut random = |lo: i32, _: i32| lo;
        let mut ctx = PmContext { world, textures: &self.textures, stuck, random: &mut random, float_time: input.realtime, sounds: Vec::new() };
        pm_move(&mut pm, &mut ctx, false);
        *movedir = pm.movedir;
        let mut to = *from;
        Self::write_back(&mut to, &pm);
        to
    }

    /// `cl_predfix`: what `SV_CheckMovingGround` (movement.md B.17.3 step 8) does before each
    /// command, as far as the client can know. Without `FL_BASEVELOCITY` (no push touched the
    /// command before) the base velocity turns into velocity, `1 + frametime/2` of it, and
    /// ends; on a pushing conveyor the server sets it again every command, which the base
    /// velocity it sent goes on standing for.
    fn check_moving_ground(world: &World, physents: &[Physent], conveyors: &[usize], ps: &mut PlayerFields, cd: &mut ClientFields, msec: u8) {
        if cd.flags & FL_BASEVELOCITY != 0 || ps.basevelocity == [0.0; 3] {
            return;
        }
        if cd.flags & FL_ONGROUND != 0 && !conveyors.is_empty() {
            // The ground entity PM_CatagorizePosition found at the end of the last command.
            let (o, hull) = (ps.origin, ps.usehull);
            let tr = gs_pmove::trace::player_trace(world, physents, hull, o, [o[0], o[1], o[2] - 2.0], 0, -1);
            let ground = usize::try_from(tr.ent).ok().and_then(|e| physents.get(e)).and_then(|pe| pe.model);
            if ground.is_some_and(|m| conveyors.contains(&m)) {
                return;
            }
        }
        let frametime = (f64::from(msec) * 0.001) as f32;
        let s = (f64::from(frametime) * 0.5 + 1.0) as f32;
        for (v, b) in cd.velocity.iter_mut().zip(ps.basevelocity) {
            *v += s * b;
        }
        ps.basevelocity = [0.0; 3];
    }
}

/// The command a pass runs from `slot`: as built, or with `cl_predfix` as the server gets it
/// (with the weapon switch a `lastinv` makes ahead of it; a frozen player's without time,
/// moves, buttons or impulse, as `SV_ParseMove` runs it).
fn pass_cmd(slot: &PredCmd, exact: bool, frozen: bool) -> UserCmd {
    if !exact {
        return slot.cmd;
    }
    let cmd = if slot.switch != 0 { UserCmd { weaponselect: slot.switch, ..slot.wire } } else { slot.wire };
    if frozen {
        return UserCmd { msec: 0, forwardmove: 0.0, sidemove: 0.0, upmove: 0.0, buttons: 0, impulse: 0, ..cmd };
    }
    cmd
}

/// Squared distance (origin and velocity) within which two slowdown runs differ only by the
/// wire's rounding of the state they start from, not by their modifiers.
const SLOWDOWN_TIE: f32 = 0.1;

/// The end modifiers of the `(error, end)` runs within [`SLOWDOWN_TIE`] of `best` (every one
/// with an infinite `best`), once each.
fn slowdown_survivors(runs: impl Iterator<Item = (f32, f32)>, best: f32) -> Vec<f32> {
    let mut ends: Vec<f32> = runs.filter(|&(err, _)| err <= best + SLOWDOWN_TIE).map(|(_, end)| end).collect();
    ends.sort_by(f32::total_cmp);
    ends.dedup();
    ends
}

/// A [`Prediction::hit_slowdown`] hypothesis: before command `at` of the run (after the last
/// when it equals their count) the hit sets the modifier and adds `knock` to the velocity.
#[derive(Debug, Clone, Copy)]
struct Hit {
    at: usize,
    modifier: f32,
    knock: Vec3,
}

/// `CBasePlayer::TakeDamage`'s knock speed, and the modifier that comes with it.
const KNOCK_SPEED: f32 = 170.0;
const KNOCK_MODIFIER: f32 = 0.65;
/// Gauss-Newton steps of [`Runs::fit_knock`] at most (a knock after the last command takes one).
const KNOCK_STEPS: usize = 6;

/// The runs [`Prediction::hit_slowdown`] weighs: the commands since the last frame from its
/// start state, against the server's state after them (origin, velocity).
struct Runs<'a, 'b> {
    prediction: &'a Prediction,
    world: &'a World,
    physents: &'a [Physent],
    moveents: &'a [Physent],
    input: &'a PredictInput<'b>,
    /// The game's weapon code ([`PostRunCmd::switch_maxspeed`]).
    post: &'a dyn PostRunCmd,
    last: &'a SlowdownFrame,
    cmds: &'a [UserCmd],
    server: (Vec3, Vec3),
}

impl Runs<'_, '_> {
    /// The run from modifier `start` with `hit`: the end state and modifier.
    fn run(&self, start: f32, hit: Option<Hit>) -> (LocalState, f32) {
        let p = self.prediction;
        let (mut state, mut m, mut movedir, mut stuck) = (self.last.state, start, self.last.movedir, p.stuck.clone());
        for i in 0..=self.cmds.len() {
            if let Some(h) = hit
                && h.at == i
            {
                m = h.modifier;
                for (v, k) in state.client.velocity.iter_mut().zip(h.knock) {
                    *v += k;
                }
            }
            if let Some(cmd) = self.cmds.get(i) {
                state = p.probe(self.world, self.physents, self.moveents, self.input, self.post, &state, cmd, &mut m, &mut movedir, &mut stuck);
            }
        }
        (state, m)
    }

    /// The server's origin and velocity minus the run's end.
    fn residual(&self, s: &LocalState) -> [f32; 6] {
        let ((o, v), (so, sv)) = ((s.player.origin, s.client.velocity), self.server);
        [so[0] - o[0], so[1] - o[1], so[2] - o[2], sv[0] - v[0], sv[1] - v[1], sv[2] - v[2]]
    }

    /// How far the run ends from the server's state (squared, origin and velocity), and the
    /// modifier it ends with.
    fn miss(&self, start: f32, hit: Option<Hit>) -> (f32, f32) {
        let (s, m) = self.run(start, hit);
        (self.residual(&s).iter().map(|r| r * r).sum(), m)
    }

    /// The knock before command `at`. Its direction is the shooter's, which the client does
    /// not know: the knock is the one that brings the run nearest the server's state
    /// (Gauss-Newton from the velocity difference without it; the damping leaves alone what
    /// no run shows). Its miss adds how far its length is from 170 units/s, or, when the moves
    /// after it show nothing of its vertical part (on the ground), how far the horizontal part
    /// is above that.
    fn fit_knock(&self, start: f32, at: usize) -> (Hit, (f32, f32)) {
        let residual = |knock: Vec3| {
            let (s, m) = self.run(start, Some(Hit { at, modifier: KNOCK_MODIFIER, knock }));
            (self.residual(&s), m)
        };
        let (r0, _) = residual([0.0; 3]);
        let mut knock = [r0[3], r0[4], r0[5]];
        let (mut r, mut m) = residual(knock);
        let mut vertical_seen = true;
        for _ in 0..KNOCK_STEPS {
            // The residual's change per unit/s of each component.
            let cols: [[f64; 6]; 3] = std::array::from_fn(|j| {
                let mut k = knock;
                k[j] += 1.0;
                let (rj, _) = residual(k);
                std::array::from_fn(|i| f64::from(rj[i] - r[i]))
            });
            let dot = |a: &[f64; 6], b: &[f64; 6]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
            let rr = r.map(f64::from);
            let mut a: [[f64; 3]; 3] = std::array::from_fn(|p| std::array::from_fn(|q| dot(&cols[p], &cols[q])));
            let b: [f64; 3] = std::array::from_fn(|p| -dot(&cols[p], &rr));
            vertical_seen = a[2][2] > 1e-4 * (a[0][0] + a[1][1]);
            let damping = 1e-3 * (a[0][0] + a[1][1] + a[2][2]) / 3.0;
            for (p, row) in a.iter_mut().enumerate() {
                row[p] += damping;
            }
            let Some(step) = solve3(a, b) else { break };
            for (k, s) in knock.iter_mut().zip(step) {
                *k = (f64::from(*k) + s) as f32;
            }
            (r, m) = residual(knock);
            if step.iter().map(|s| s * s).sum::<f64>() < 1e-6 {
                break;
            }
        }
        let off = if vertical_seen { length(knock) - KNOCK_SPEED } else { (length([knock[0], knock[1], 0.0]) - KNOCK_SPEED).max(0.0) };
        let miss = r.iter().map(|x| x * x).sum::<f32>() + off * off;
        (Hit { at, modifier: KNOCK_MODIFIER, knock }, (miss, m))
    }
}

/// `a x = b` by Cramer's rule; `None` when `a` is singular.
fn solve3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: &[[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(&a);
    if d == 0.0 || !d.is_finite() {
        return None;
    }
    Some(std::array::from_fn(|j| {
        let mut m = a;
        for (row, bi) in m.iter_mut().zip(b) {
            row[j] = bi;
        }
        det(&m) / d
    }))
}

/// What [`Prediction::hit_slowdown`] carries from one received frame to the next.
#[derive(Debug, Default)]
struct Slowdown {
    /// The frame (acknowledged command, server time) `seed` was worked out for.
    frame: Option<(u32, u64)>,
    /// The modifier after the acknowledged command.
    seed: f32,
    last: Option<SlowdownFrame>,
    /// After a hit: the values the modifier can have after `last`'s command, for the next frame
    /// to pick from.
    pending: Vec<f32>,
}

/// The last received frame as [`Prediction::hit_slowdown`] left it.
#[derive(Debug, Clone, Copy)]
struct SlowdownFrame {
    ack: u32,
    /// The pass's start state for it.
    state: LocalState,
    health: f32,
    modifier: f32,
    movedir: Vec3,
}

/// What every command of one prediction pass shares.
struct Pass<'a, 'b> {
    world: &'a World,
    /// World, solid entities and players (`EV_SetSolidPlayers`).
    physents: &'a [Physent],
    moveents: &'a [Physent],
    input: &'a PredictInput<'b>,
    events: &'a mut EventQueue,
    post: &'a mut dyn PostRunCmd,
    /// `cls.spectator`'s camera pmove (`CL_MoveSpectatorCamera`).
    spectator: bool,
    /// The HUD's pending camera jump.
    jump: Option<([f32; 3], [f32; 3])>,
}
