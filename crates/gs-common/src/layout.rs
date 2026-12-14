//! GoldSrc's C structures by byte offset, for the code keeping them as byte images (delta
//! records, demo files, `ref_params_t`, HPAK directories): one place says where a field lies.
//! Arrays give their first element's offset; their elements follow at their size.

/// `entity_state_t`; also the layout of player and custom (beam) states.
pub mod entity_state {
    pub const SIZE: usize = 340;
    pub const ENTITY_TYPE: usize = 0;
    pub const NUMBER: usize = 4;
    pub const MSG_TIME: usize = 8;
    pub const MESSAGENUM: usize = 12;
    pub const ORIGIN: usize = 16;
    pub const ANGLES: usize = 28;
    pub const MODELINDEX: usize = 40;
    pub const SEQUENCE: usize = 44;
    pub const FRAME: usize = 48;
    pub const COLORMAP: usize = 52;
    pub const SKIN: usize = 56;
    pub const SOLID: usize = 58;
    pub const EFFECTS: usize = 60;
    pub const SCALE: usize = 64;
    pub const EFLAGS: usize = 68;
    pub const RENDERMODE: usize = 72;
    pub const RENDERAMT: usize = 76;
    /// `color24`: three bytes.
    pub const RENDERCOLOR: usize = 80;
    pub const RENDERFX: usize = 84;
    pub const MOVETYPE: usize = 88;
    pub const ANIMTIME: usize = 92;
    pub const FRAMERATE: usize = 96;
    pub const BODY: usize = 100;
    /// Four bytes.
    pub const CONTROLLER: usize = 104;
    /// Two bytes.
    pub const BLENDING: usize = 108;
    pub const VELOCITY: usize = 112;
    pub const MINS: usize = 124;
    pub const MAXS: usize = 136;
    pub const AIMENT: usize = 148;
    pub const OWNER: usize = 152;
    pub const FRICTION: usize = 156;
    pub const GRAVITY: usize = 160;
    pub const TEAM: usize = 164;
    pub const PLAYERCLASS: usize = 168;
    pub const HEALTH: usize = 172;
    pub const SPECTATOR: usize = 176;
    pub const WEAPONMODEL: usize = 180;
    pub const GAITSEQUENCE: usize = 184;
    pub const BASEVELOCITY: usize = 188;
    pub const USEHULL: usize = 200;
    pub const OLDBUTTONS: usize = 204;
    pub const ONGROUND: usize = 208;
    pub const STEP_LEFT: usize = 212;
    pub const FALL_VELOCITY: usize = 216;
    pub const WEAPONANIM: usize = 224;
    pub const STARTPOS: usize = 228;
    pub const ENDPOS: usize = 240;
    pub const IMPACTTIME: usize = 252;
    pub const STARTTIME: usize = 256;
    /// `iuser1`..`iuser4`.
    pub const IUSER: usize = 260;
    /// `fuser1`..`fuser4`.
    pub const FUSER: usize = 276;
    /// `vuser1`..`vuser4`.
    pub const VUSER: usize = 292;
}

/// `clientdata_t`: the local player's state from `svc_clientdata`.
pub mod clientdata {
    pub const SIZE: usize = 476;
    pub const ORIGIN: usize = 0;
    pub const VELOCITY: usize = 12;
    pub const VIEWMODEL: usize = 24;
    pub const PUNCHANGLE: usize = 28;
    pub const FLAGS: usize = 40;
    pub const WATERLEVEL: usize = 44;
    pub const WATERTYPE: usize = 48;
    pub const VIEW_OFS: usize = 52;
    pub const HEALTH: usize = 64;
    pub const IN_DUCK: usize = 68;
    pub const WEAPONS: usize = 72;
    pub const TIME_STEP_SOUND: usize = 76;
    pub const DUCK_TIME: usize = 80;
    pub const SWIM_TIME: usize = 84;
    pub const WATERJUMPTIME: usize = 88;
    pub const MAXSPEED: usize = 92;
    pub const FOV: usize = 96;
    pub const WEAPONANIM: usize = 100;
    pub const M_ID: usize = 104;
    pub const AMMO_SHELLS: usize = 108;
    pub const AMMO_NAILS: usize = 112;
    pub const AMMO_CELLS: usize = 116;
    pub const AMMO_ROCKETS: usize = 120;
    pub const NEXT_ATTACK: usize = 124;
    pub const TFSTATE: usize = 128;
    pub const PUSHMSEC: usize = 132;
    pub const DEADFLAG: usize = 136;
    /// `char[256]`.
    pub const PHYSINFO: usize = 140;
    pub const PHYSINFO_LEN: usize = 256;
    pub const IUSER: usize = 396;
    pub const FUSER: usize = 412;
    pub const VUSER: usize = 428;
}

/// `weapon_data_t`.
pub mod weapon_data {
    pub const SIZE: usize = 88;
    pub const ID: usize = 0;
    pub const CLIP: usize = 4;
    pub const NEXT_PRIMARY_ATTACK: usize = 8;
    pub const NEXT_SECONDARY_ATTACK: usize = 12;
    pub const TIME_WEAPON_IDLE: usize = 16;
    pub const IN_RELOAD: usize = 20;
    pub const IN_SPECIAL_RELOAD: usize = 24;
    pub const NEXT_RELOAD: usize = 28;
    pub const PUMP_TIME: usize = 32;
    pub const RELOAD_TIME: usize = 36;
    pub const AIMED_DAMAGE: usize = 40;
    pub const NEXT_AIM_BONUS: usize = 44;
    pub const IN_ZOOM: usize = 48;
    pub const WEAPON_STATE: usize = 52;
    pub const IUSER: usize = 56;
    pub const FUSER: usize = 72;
}

/// `event_args_t`.
pub mod event_args {
    pub const SIZE: usize = 72;
    pub const FLAGS: usize = 0;
    pub const ENTINDEX: usize = 4;
    pub const ORIGIN: usize = 8;
    pub const ANGLES: usize = 20;
    pub const VELOCITY: usize = 32;
    pub const DUCKING: usize = 44;
    pub const FPARAM1: usize = 48;
    pub const FPARAM2: usize = 52;
    pub const IPARAM1: usize = 56;
    pub const IPARAM2: usize = 60;
    pub const BPARAM1: usize = 64;
    pub const BPARAM2: usize = 68;
}

/// `usercmd_t`.
pub mod usercmd {
    pub const SIZE: usize = 52;
    /// `short`.
    pub const LERP_MSEC: usize = 0;
    /// A byte.
    pub const MSEC: usize = 2;
    pub const VIEWANGLES: usize = 4;
    pub const FORWARDMOVE: usize = 16;
    pub const SIDEMOVE: usize = 20;
    pub const UPMOVE: usize = 24;
    /// A byte.
    pub const LIGHTLEVEL: usize = 28;
    /// `unsigned short`.
    pub const BUTTONS: usize = 30;
    /// A byte.
    pub const IMPULSE: usize = 32;
    /// A byte.
    pub const WEAPONSELECT: usize = 33;
    pub const IMPACT_INDEX: usize = 36;
    pub const IMPACT_POSITION: usize = 40;
}

/// `delta_description_t`, as `svc_deltadescription` sends it.
pub mod delta_description {
    pub const SIZE: usize = 68;
    pub const FIELD_TYPE: usize = 0;
    /// `char[32]`.
    pub const FIELD_NAME: usize = 4;
    pub const FIELD_NAME_LEN: usize = 32;
    pub const FIELD_OFFSET: usize = 36;
    pub const FIELD_SIZE: usize = 40;
    pub const SIGNIFICANT_BITS: usize = 44;
    pub const PREMULTIPLY: usize = 48;
    pub const POSTMULTIPLY: usize = 52;
}

/// `movevars_t`.
pub mod movevars {
    pub const SIZE: usize = 0x84;
    /// The sixteen floats `gravity` to `waveHeight`, in `svc_newmovevars`' order.
    pub const FLOATS: usize = 0;
    pub const FOOTSTEPS: usize = 0x40;
    /// `char[32]`.
    pub const SKYNAME: usize = 0x44;
    pub const SKYNAME_LEN: usize = 32;
    /// The eight floats `rollangle` to `skyvec_z`, in `svc_newmovevars`' order.
    pub const ROLLANGLE: usize = 0x64;
}

/// `ref_params_t` (pointers 32-bit, as demos keep it).
pub mod ref_params {
    pub const SIZE: usize = 0xE8;
    pub const VIEWORG: usize = 0x00;
    pub const VIEWANGLES: usize = 0x0C;
    pub const SIMVEL: usize = 0x58;
    pub const SIMORG: usize = 0x64;
    pub const VIEWHEIGHT: usize = 0x70;
    /// `cmd`, `movevars` and `viewport[4]`: what a demo's copy leaves as the client has them.
    pub const CMD: usize = 0xC8;
    pub const VIEWPORT_END: usize = 0xE0;
}

/// A demo frame's view (`demo_info_t`): its time stamp, `ref_params_t`, `usercmd_t`,
/// `movevars_t`, the view model's origin and index.
pub mod demo_info {
    pub const SIZE: usize = 0x1B4;
    pub const REF_PARAMS: usize = 4;
    pub const VIEW: usize = 0x1A4;
    pub const VIEWMODEL: usize = 0x1B0;
}

/// `demoheader_t`.
pub mod demo_header {
    pub const SIZE: usize = 0x220;
    /// `"HLDEMO"` in `char[8]`.
    pub const MAGIC: usize = 0;
    pub const DEMO_PROTOCOL: usize = 8;
    pub const NET_PROTOCOL: usize = 12;
    /// `char[260]`.
    pub const MAP_NAME: usize = 16;
    /// `char[260]`.
    pub const GAME_DIR: usize = 276;
    pub const PATH_LEN: usize = 260;
    pub const MAP_CRC: usize = 536;
    pub const DIRECTORY_OFFSET: usize = 540;
}

/// `demoentry_t`: a demo directory's entry.
pub mod demo_entry {
    pub const SIZE: usize = 0x5C;
    pub const ENTRY_TYPE: usize = 0;
    /// `char[64]`.
    pub const DESCRIPTION: usize = 4;
    pub const FLAGS: usize = 0x44;
    pub const CD_TRACK: usize = 0x48;
    pub const TRACK_TIME: usize = 0x4C;
    pub const FRAMES: usize = 0x50;
    pub const OFFSET: usize = 0x54;
    pub const FILE_LENGTH: usize = 0x58;
}

/// `resource_t` as HPAK directories keep it (its list pointers zeroed).
pub mod resource {
    pub const SIZE: usize = 136;
    /// `char[64]`.
    pub const FILE_NAME: usize = 0;
    pub const FILE_NAME_LEN: usize = 64;
    pub const TYPE: usize = 64;
    pub const INDEX: usize = 68;
    pub const DOWNLOAD_SIZE: usize = 72;
    /// A byte.
    pub const FLAGS: usize = 76;
    /// Sixteen bytes.
    pub const MD5: usize = 77;
    /// Thirty-two bytes.
    pub const RESERVED: usize = 94;
}
