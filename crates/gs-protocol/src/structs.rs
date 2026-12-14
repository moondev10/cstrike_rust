//! Delta-encoded records as C-layout byte images (offsets from docs/re/net-messages.md §4.5,
//! named in [`gs_common::layout`]) with typed accessors. Keeping the original layout lets
//! server-sent field offsets apply directly.

use gs_common::layout::{clientdata as cd, entity_state as es, event_args as ea, usercmd as uc, weapon_data as wd};

use crate::delta::size;

macro_rules! record {
    ($(#[$doc:meta])* $name:ident, $size:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq)]
        pub struct $name(pub Box<[u8; $size]>);

        impl Default for $name {
            fn default() -> Self {
                Self(Box::new([0u8; $size]))
            }
        }

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }

        impl $name {
            pub const SIZE: usize = $size;

            pub fn bytes(&self) -> &[u8] {
                &self.0[..]
            }

            pub fn bytes_mut(&mut self) -> &mut [u8] {
                &mut self.0[..]
            }

            fn f32_at(&self, off: usize) -> f32 {
                f32::from_le_bytes([self.0[off], self.0[off + 1], self.0[off + 2], self.0[off + 3]])
            }

            fn i32_at(&self, off: usize) -> i32 {
                i32::from_le_bytes([self.0[off], self.0[off + 1], self.0[off + 2], self.0[off + 3]])
            }

            #[allow(dead_code)]
            fn i16_at(&self, off: usize) -> i16 {
                i16::from_le_bytes([self.0[off], self.0[off + 1]])
            }

            #[allow(dead_code)]
            fn vec3_at(&self, off: usize) -> [f32; 3] {
                [self.f32_at(off), self.f32_at(off + 4), self.f32_at(off + 8)]
            }

            fn set_f32(&mut self, off: usize, v: f32) {
                self.0[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }

            #[allow(dead_code)]
            fn set_i32(&mut self, off: usize, v: i32) {
                self.0[off..off + 4].copy_from_slice(&v.to_le_bytes());
            }

            #[allow(dead_code)]
            fn set_vec3(&mut self, off: usize, v: [f32; 3]) {
                for (i, c) in v.iter().enumerate() {
                    self.set_f32(off + i * 4, *c);
                }
            }
        }
    };
}

macro_rules! getters {
    ($ty:ident { $($name:ident: $kind:ident @ $off:expr),* $(,)? }) => {
        impl $ty {
            $(getters!(@one $name $kind $off);)*
        }
    };
    (@one $name:ident f32 $off:expr) => { pub fn $name(&self) -> f32 { self.f32_at($off) } };
    (@one $name:ident i32 $off:expr) => { pub fn $name(&self) -> i32 { self.i32_at($off) } };
    (@one $name:ident i16 $off:expr) => { pub fn $name(&self) -> i16 { self.i16_at($off) } };
    (@one $name:ident u8 $off:expr) => { pub fn $name(&self) -> u8 { self.0[$off] } };
    (@one $name:ident vec3 $off:expr) => { pub fn $name(&self) -> [f32; 3] { self.vec3_at($off) } };
}

macro_rules! setters {
    ($ty:ident { $($name:ident: $kind:ident @ $off:expr),* $(,)? }) => {
        impl $ty {
            $(setters!(@one $name $kind $off);)*
        }
    };
    (@one $name:ident f32 $off:expr) => { pub fn $name(&mut self, v: f32) { self.set_f32($off, v) } };
    (@one $name:ident i32 $off:expr) => { pub fn $name(&mut self, v: i32) { self.set_i32($off, v) } };
    (@one $name:ident vec3 $off:expr) => { pub fn $name(&mut self, v: [f32; 3]) { self.set_vec3($off, v) } };
}

record!(
    /// `entity_state_t` (340 bytes); also the layout of player and custom (beam) states.
    EntityState,
    size::ENTITY_STATE
);
getters!(EntityState {
    entity_type: i32 @ es::ENTITY_TYPE, number: i32 @ es::NUMBER, msg_time: f32 @ es::MSG_TIME,
    messagenum: i32 @ es::MESSAGENUM, origin: vec3 @ es::ORIGIN, angles: vec3 @ es::ANGLES,
    modelindex: i32 @ es::MODELINDEX, sequence: i32 @ es::SEQUENCE, frame: f32 @ es::FRAME,
    colormap: i32 @ es::COLORMAP, skin: i16 @ es::SKIN, solid: i16 @ es::SOLID, effects: i32 @ es::EFFECTS,
    scale: f32 @ es::SCALE, eflags: i32 @ es::EFLAGS, rendermode: i32 @ es::RENDERMODE,
    renderamt: i32 @ es::RENDERAMT, renderfx: i32 @ es::RENDERFX, movetype: i32 @ es::MOVETYPE,
    animtime: f32 @ es::ANIMTIME, framerate: f32 @ es::FRAMERATE, body: i32 @ es::BODY,
    velocity: vec3 @ es::VELOCITY, mins: vec3 @ es::MINS, maxs: vec3 @ es::MAXS, aiment: i32 @ es::AIMENT,
    owner: i32 @ es::OWNER, friction: f32 @ es::FRICTION, gravity: f32 @ es::GRAVITY, team: i32 @ es::TEAM,
    playerclass: i32 @ es::PLAYERCLASS, health: i32 @ es::HEALTH, spectator: i32 @ es::SPECTATOR,
    weaponmodel: i32 @ es::WEAPONMODEL, gaitsequence: i32 @ es::GAITSEQUENCE,
    basevelocity: vec3 @ es::BASEVELOCITY, usehull: i32 @ es::USEHULL, oldbuttons: i32 @ es::OLDBUTTONS,
    onground: i32 @ es::ONGROUND, step_left: i32 @ es::STEP_LEFT, fall_velocity: f32 @ es::FALL_VELOCITY,
    weaponanim: i32 @ es::WEAPONANIM, startpos: vec3 @ es::STARTPOS, endpos: vec3 @ es::ENDPOS,
    impacttime: f32 @ es::IMPACTTIME, starttime: f32 @ es::STARTTIME,
    iuser1: i32 @ es::IUSER, iuser2: i32 @ es::IUSER + 4, iuser3: i32 @ es::IUSER + 8, iuser4: i32 @ es::IUSER + 12,
    fuser1: f32 @ es::FUSER, fuser2: f32 @ es::FUSER + 4, fuser3: f32 @ es::FUSER + 8, fuser4: f32 @ es::FUSER + 12,
    vuser1: vec3 @ es::VUSER, vuser2: vec3 @ es::VUSER + 12, vuser3: vec3 @ es::VUSER + 24, vuser4: vec3 @ es::VUSER + 36,
});
setters!(EntityState {
    set_basevelocity: vec3 @ es::BASEVELOCITY, set_friction: f32 @ es::FRICTION, set_gravity: f32 @ es::GRAVITY,
});

impl EntityState {
    pub fn rendercolor(&self) -> [u8; 3] {
        [self.0[es::RENDERCOLOR], self.0[es::RENDERCOLOR + 1], self.0[es::RENDERCOLOR + 2]]
    }

    pub fn controller(&self) -> [u8; 4] {
        [self.0[es::CONTROLLER], self.0[es::CONTROLLER + 1], self.0[es::CONTROLLER + 2], self.0[es::CONTROLLER + 3]]
    }

    pub fn blending(&self) -> [u8; 2] {
        [self.0[es::BLENDING], self.0[es::BLENDING + 1]]
    }

    pub fn set_entity_type(&mut self, v: i32) {
        self.set_i32(es::ENTITY_TYPE, v);
    }

    pub fn set_number(&mut self, v: i32) {
        self.set_i32(es::NUMBER, v);
    }

    pub fn set_msg_time(&mut self, v: f32) {
        self.set_f32(es::MSG_TIME, v);
    }

    pub fn set_messagenum(&mut self, v: i32) {
        self.set_i32(es::MESSAGENUM, v);
    }

    pub fn set_origin(&mut self, v: [f32; 3]) {
        self.set_vec3(es::ORIGIN, v);
    }

    pub fn set_angles(&mut self, v: [f32; 3]) {
        self.set_vec3(es::ANGLES, v);
    }

    pub fn set_movetype(&mut self, v: i32) {
        self.set_i32(es::MOVETYPE, v);
    }

    pub fn set_animtime(&mut self, v: f32) {
        self.set_f32(es::ANIMTIME, v);
    }

    pub fn set_controller(&mut self, v: [u8; 4]) {
        self.0[es::CONTROLLER..es::CONTROLLER + 4].copy_from_slice(&v);
    }

    pub fn set_blending(&mut self, v: [u8; 2]) {
        self.0[es::BLENDING..es::BLENDING + 2].copy_from_slice(&v);
    }

    pub fn set_renderamt(&mut self, v: i32) {
        self.set_i32(es::RENDERAMT, v);
    }

    pub fn set_sequence(&mut self, v: i32) {
        self.set_i32(es::SEQUENCE, v);
    }

    pub fn set_gaitsequence(&mut self, v: i32) {
        self.set_i32(es::GAITSEQUENCE, v);
    }

    pub fn set_modelindex(&mut self, v: i32) {
        self.set_i32(es::MODELINDEX, v);
    }

    pub fn set_frame(&mut self, v: f32) {
        self.set_f32(es::FRAME, v);
    }

    pub fn set_framerate(&mut self, v: f32) {
        self.set_f32(es::FRAMERATE, v);
    }

    pub fn set_body(&mut self, v: i32) {
        self.set_i32(es::BODY, v);
    }

    pub fn set_colormap(&mut self, v: i32) {
        self.set_i32(es::COLORMAP, v);
    }

    pub fn set_skin(&mut self, v: i16) {
        self.0[es::SKIN..es::SKIN + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub fn set_effects(&mut self, v: i32) {
        self.set_i32(es::EFFECTS, v);
    }

    pub fn set_scale(&mut self, v: f32) {
        self.set_f32(es::SCALE, v);
    }

    pub fn set_rendermode(&mut self, v: i32) {
        self.set_i32(es::RENDERMODE, v);
    }

    pub fn set_rendercolor(&mut self, v: [u8; 3]) {
        self.0[es::RENDERCOLOR..es::RENDERCOLOR + 3].copy_from_slice(&v);
    }

    pub fn set_renderfx(&mut self, v: i32) {
        self.set_i32(es::RENDERFX, v);
    }
}

record!(
    /// `clientdata_t` (476 bytes): the local player's state from `svc_clientdata`.
    ClientData,
    size::CLIENT_DATA
);
getters!(ClientData {
    origin: vec3 @ cd::ORIGIN, velocity: vec3 @ cd::VELOCITY, viewmodel: i32 @ cd::VIEWMODEL,
    punchangle: vec3 @ cd::PUNCHANGLE, flags: i32 @ cd::FLAGS, waterlevel: i32 @ cd::WATERLEVEL,
    watertype: i32 @ cd::WATERTYPE, view_ofs: vec3 @ cd::VIEW_OFS, health: f32 @ cd::HEALTH,
    in_duck: i32 @ cd::IN_DUCK, weapons: i32 @ cd::WEAPONS, time_step_sound: i32 @ cd::TIME_STEP_SOUND,
    duck_time: i32 @ cd::DUCK_TIME, swim_time: i32 @ cd::SWIM_TIME, waterjumptime: i32 @ cd::WATERJUMPTIME,
    maxspeed: f32 @ cd::MAXSPEED, fov: f32 @ cd::FOV, weaponanim: i32 @ cd::WEAPONANIM, m_id: i32 @ cd::M_ID,
    ammo_shells: i32 @ cd::AMMO_SHELLS, ammo_nails: i32 @ cd::AMMO_NAILS, ammo_cells: i32 @ cd::AMMO_CELLS,
    ammo_rockets: i32 @ cd::AMMO_ROCKETS, next_attack: f32 @ cd::NEXT_ATTACK, tfstate: i32 @ cd::TFSTATE,
    pushmsec: i32 @ cd::PUSHMSEC, deadflag: i32 @ cd::DEADFLAG,
    iuser1: i32 @ cd::IUSER, iuser2: i32 @ cd::IUSER + 4, iuser3: i32 @ cd::IUSER + 8, iuser4: i32 @ cd::IUSER + 12,
    fuser1: f32 @ cd::FUSER, fuser2: f32 @ cd::FUSER + 4, fuser3: f32 @ cd::FUSER + 8, fuser4: f32 @ cd::FUSER + 12,
    vuser1: vec3 @ cd::VUSER, vuser2: vec3 @ cd::VUSER + 12, vuser3: vec3 @ cd::VUSER + 24, vuser4: vec3 @ cd::VUSER + 36,
});
setters!(ClientData {
    set_origin: vec3 @ cd::ORIGIN, set_velocity: vec3 @ cd::VELOCITY, set_punchangle: vec3 @ cd::PUNCHANGLE,
    set_view_ofs: vec3 @ cd::VIEW_OFS, set_maxspeed: f32 @ cd::MAXSPEED, set_next_attack: f32 @ cd::NEXT_ATTACK,
    set_fuser1: f32 @ cd::FUSER, set_fuser2: f32 @ cd::FUSER + 4, set_fuser3: f32 @ cd::FUSER + 8, set_fuser4: f32 @ cd::FUSER + 12,
});

impl ClientData {
    /// `physinfo` key/value string.
    pub fn physinfo(&self) -> String {
        let raw = &self.0[cd::PHYSINFO..cd::PHYSINFO + cd::PHYSINFO_LEN];
        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
        String::from_utf8_lossy(&raw[..end]).into_owned()
    }

    pub fn set_health(&mut self, v: f32) {
        self.set_f32(cd::HEALTH, v);
    }
}

record!(
    /// `weapon_data_t` (88 bytes).
    WeaponData,
    size::WEAPON_DATA
);
getters!(WeaponData {
    id: i32 @ wd::ID, clip: i32 @ wd::CLIP, next_primary_attack: f32 @ wd::NEXT_PRIMARY_ATTACK,
    next_secondary_attack: f32 @ wd::NEXT_SECONDARY_ATTACK, time_weapon_idle: f32 @ wd::TIME_WEAPON_IDLE,
    in_reload: i32 @ wd::IN_RELOAD, in_special_reload: i32 @ wd::IN_SPECIAL_RELOAD, next_reload: f32 @ wd::NEXT_RELOAD,
    pump_time: f32 @ wd::PUMP_TIME, reload_time: f32 @ wd::RELOAD_TIME, aimed_damage: f32 @ wd::AIMED_DAMAGE,
    next_aim_bonus: f32 @ wd::NEXT_AIM_BONUS, in_zoom: i32 @ wd::IN_ZOOM, weapon_state: i32 @ wd::WEAPON_STATE,
    iuser1: i32 @ wd::IUSER, iuser2: i32 @ wd::IUSER + 4, iuser3: i32 @ wd::IUSER + 8, iuser4: i32 @ wd::IUSER + 12,
    fuser1: f32 @ wd::FUSER, fuser2: f32 @ wd::FUSER + 4, fuser3: f32 @ wd::FUSER + 8, fuser4: f32 @ wd::FUSER + 12,
});
setters!(WeaponData {
    set_id: i32 @ wd::ID, set_clip: i32 @ wd::CLIP, set_next_primary_attack: f32 @ wd::NEXT_PRIMARY_ATTACK,
    set_next_secondary_attack: f32 @ wd::NEXT_SECONDARY_ATTACK, set_time_weapon_idle: f32 @ wd::TIME_WEAPON_IDLE,
    set_in_reload: i32 @ wd::IN_RELOAD, set_in_special_reload: i32 @ wd::IN_SPECIAL_RELOAD,
    set_next_reload: f32 @ wd::NEXT_RELOAD, set_pump_time: f32 @ wd::PUMP_TIME, set_reload_time: f32 @ wd::RELOAD_TIME,
    set_aimed_damage: f32 @ wd::AIMED_DAMAGE, set_next_aim_bonus: f32 @ wd::NEXT_AIM_BONUS, set_in_zoom: i32 @ wd::IN_ZOOM,
    set_weapon_state: i32 @ wd::WEAPON_STATE, set_iuser1: i32 @ wd::IUSER, set_iuser2: i32 @ wd::IUSER + 4,
    set_iuser3: i32 @ wd::IUSER + 8, set_iuser4: i32 @ wd::IUSER + 12, set_fuser1: f32 @ wd::FUSER,
    set_fuser2: f32 @ wd::FUSER + 4, set_fuser3: f32 @ wd::FUSER + 8, set_fuser4: f32 @ wd::FUSER + 12,
});

record!(
    /// `event_args_t` (72 bytes).
    EventArgs,
    size::EVENT_ARGS
);
getters!(EventArgs {
    flags: i32 @ ea::FLAGS, entindex: i32 @ ea::ENTINDEX, origin: vec3 @ ea::ORIGIN, angles: vec3 @ ea::ANGLES,
    velocity: vec3 @ ea::VELOCITY, ducking: i32 @ ea::DUCKING, fparam1: f32 @ ea::FPARAM1, fparam2: f32 @ ea::FPARAM2,
    iparam1: i32 @ ea::IPARAM1, iparam2: i32 @ ea::IPARAM2, bparam1: i32 @ ea::BPARAM1, bparam2: i32 @ ea::BPARAM2,
});
setters!(EventArgs {
    set_flags: i32 @ ea::FLAGS, set_entindex: i32 @ ea::ENTINDEX, set_ducking: i32 @ ea::DUCKING,
    set_fparam1: f32 @ ea::FPARAM1, set_fparam2: f32 @ ea::FPARAM2, set_iparam1: i32 @ ea::IPARAM1,
    set_iparam2: i32 @ ea::IPARAM2, set_bparam1: i32 @ ea::BPARAM1, set_bparam2: i32 @ ea::BPARAM2,
});

impl EventArgs {
    pub fn set_origin(&mut self, v: [f32; 3]) {
        self.set_vec3(ea::ORIGIN, v);
    }

    pub fn set_angles(&mut self, v: [f32; 3]) {
        self.set_vec3(ea::ANGLES, v);
    }

    pub fn set_velocity(&mut self, v: [f32; 3]) {
        self.set_vec3(ea::VELOCITY, v);
    }
}

/// `usercmd_t` in typed form; converted to the 52-byte image for encoding.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UserCmd {
    pub lerp_msec: i16,
    pub msec: u8,
    pub viewangles: [f32; 3],
    pub forwardmove: f32,
    pub sidemove: f32,
    pub upmove: f32,
    pub lightlevel: u8,
    pub buttons: u16,
    pub impulse: u8,
    pub weaponselect: u8,
    pub impact_index: i32,
    pub impact_position: [f32; 3],
}

impl UserCmd {
    pub fn to_bytes(&self) -> [u8; size::USERCMD] {
        let mut b = [0u8; size::USERCMD];
        let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
        put(uc::LERP_MSEC, &self.lerp_msec.to_le_bytes());
        put(uc::MSEC, &[self.msec]);
        for (i, a) in self.viewangles.iter().enumerate() {
            put(uc::VIEWANGLES + i * 4, &a.to_le_bytes());
        }
        put(uc::FORWARDMOVE, &self.forwardmove.to_le_bytes());
        put(uc::SIDEMOVE, &self.sidemove.to_le_bytes());
        put(uc::UPMOVE, &self.upmove.to_le_bytes());
        put(uc::LIGHTLEVEL, &[self.lightlevel]);
        put(uc::BUTTONS, &self.buttons.to_le_bytes());
        put(uc::IMPULSE, &[self.impulse]);
        put(uc::WEAPONSELECT, &[self.weaponselect]);
        put(uc::IMPACT_INDEX, &self.impact_index.to_le_bytes());
        for (i, p) in self.impact_position.iter().enumerate() {
            put(uc::IMPACT_POSITION + i * 4, &p.to_le_bytes());
        }
        b
    }

    pub fn from_bytes(b: &[u8; size::USERCMD]) -> Self {
        let f = |o: usize| f32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let v = |o: usize| [f(o), f(o + 4), f(o + 8)];
        Self {
            lerp_msec: i16::from_le_bytes([b[uc::LERP_MSEC], b[uc::LERP_MSEC + 1]]),
            msec: b[uc::MSEC],
            viewangles: v(uc::VIEWANGLES),
            forwardmove: f(uc::FORWARDMOVE),
            sidemove: f(uc::SIDEMOVE),
            upmove: f(uc::UPMOVE),
            lightlevel: b[uc::LIGHTLEVEL],
            buttons: u16::from_le_bytes([b[uc::BUTTONS], b[uc::BUTTONS + 1]]),
            impulse: b[uc::IMPULSE],
            weaponselect: b[uc::WEAPONSELECT],
            impact_index: i32::from_le_bytes([b[uc::IMPACT_INDEX], b[uc::IMPACT_INDEX + 1], b[uc::IMPACT_INDEX + 2], b[uc::IMPACT_INDEX + 3]]),
            impact_position: v(uc::IMPACT_POSITION),
        }
    }
}
