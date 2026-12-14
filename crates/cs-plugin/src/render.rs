//! The frame for plugins that draw parts of it their own way: each takes what the engine would
//! draw — the world's surfaces, brush entities' surfaces, the view model, player models — which
//! the engine then leaves out, and adds draws of its own at the stages of the frame's pass
//! ([`Stage`]: with the world, after the opaque entities, after the translucent ones, with the
//! view model). A draw may record passes of its own before the frame's
//! ([`LayerDraw::prepare`]): a world drawn another way entirely (shadow maps, a G-buffer) goes in
//! at [`Stage::World`] in place of the engine's.

use std::sync::Arc;

use cs_client::weapons::WeaponAction;
use gs_render::{BrushInstance, LayerDraw, Stage, StudioLight, View};
use gs_studio::anim::Mat3x4;
use gs_studio::model::StudioModel;

/// The engine's view model this frame, for the plugin that named a stand-in for it
/// ([`crate::Plugin::view_model_stand_in`]).
#[derive(Debug, Clone, Copy)]
pub struct ViewModel<'a> {
    /// The model the plugin named.
    pub model: &'a str,
    /// `refdef.gun_origin` / `gun_angles` (the view model entity, bob included).
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    /// What a view model of its own moves by.
    pub motion: ViewMotion,
    pub light: StudioLight,
    /// The view model animation started since the last frame, if any: what the weapon code
    /// that started it says it is, or else what its sequence shows
    /// ([`WeaponAction::of_sequence`]).
    pub action: Option<WeaponAction>,
    /// The seconds since that animation started: more than a frame's when it started while
    /// the view model was not drawn (zoomed in), where the engine's sequence plays on unseen.
    pub action_age: f32,
    /// The gun's silencer is on once the sequence playing has played
    /// ([`cs_client::weapons::silenced_after`]).
    pub silenced: bool,
    /// The engine mirrors its model.
    pub mirrored: bool,
    /// The local player's own; else that of the player watched through their eyes.
    pub own: bool,
    /// The team of the player whose it is (`TeamInfo`: 1 T, 2 CT, else none).
    pub team: i32,
    /// The current weapon's clip and its ammunition in reserve, as the HUD shows them.
    pub ammo: Option<(i32, i32)>,
    /// The seconds before the player may attack again (the newest prediction's
    /// `m_flNextAttack` and the held weapon's `m_flNextPrimaryAttack`): how long the draw,
    /// reload or silencer change playing still holds them. `None` for another player's view
    /// model (watching someone).
    pub busy_for: Option<f32>,
    /// The engine model's attachments (0–3) its muzzle flash events fired at this frame, when
    /// the plugin draws the flashes ([`crate::Takeover::ViewModelFlashes`]).
    pub flashes: &'a [usize],
    /// The shells the engine left out for the plugin to eject since the last frame, when it
    /// draws them ([`crate::Takeover::ViewModelShells`]).
    pub shells: u32,
}

/// The sniper scope the HUD shows this frame (`CHudSniperScope`'s condition), for a plugin that
/// draws it in the original's place ([`cs_client::hud::HudElement::SniperScope`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scope {
    /// The field of view zoomed to (`gHUD.m_iFOV`: 40, then 10 or 15).
    pub fov: f32,
    /// The spread the rifle's next shot has as the player stands or moves now, and the one it
    /// has standing still on the ground ([`cs_client::weapons::ClientWeapons::scoped_spread`]).
    pub spread: f32,
    pub steady: f32,
    /// The seconds since the player was last hurt (`Damage` with damage taken), if ever.
    pub hurt_for: Option<f32>,
}

/// The local player's gun this frame, for a plugin drawing the crosshair in the original's
/// place ([`cs_client::hud::HudElement::Crosshair`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    /// The weapon (`m_iId`), and whether it is in the second of its modes (the silencer off,
    /// the burst on, zoomed in).
    pub weapon: i32,
    pub second: bool,
    /// The spread its next shot has as the player stands or moves now, and what its shots
    /// since its draw added to it ([`cs_client::weapons::ClientWeapons::spread`]; none for what
    /// fires no bullets).
    pub spread: f32,
    pub penalty: f32,
    /// `m_iShotsFired`, and the draw still holding the player.
    pub shots: i32,
    pub drawing: bool,
    /// Where the shots go: the player's view angles (`v_angle`) turned by the punch the weapon
    /// code gives them (`punchangle`, the engine's, whatever the view shows of it).
    pub angles: [f32; 3],
    /// On the ground, ducking, and the speed over it.
    pub on_ground: bool,
    pub ducking: bool,
    pub speed: f32,
}

/// A flashbang's blinding of the view this frame (the engine's white `ScreenFade`), for a
/// plugin that draws it its own way ([`crate::Takeover::ScreenFlash`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flash {
    /// The seconds since it began and how long it lasts (its hold and its fade).
    pub age: f32,
    pub length: f32,
    /// The white's opacity at its fullest and now (0–1), as the engine would draw it.
    pub max_alpha: f32,
    pub alpha: f32,
}

/// What went off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grenade {
    /// An HE grenade (`CGrenade::Explode3`'s first `TE_EXPLOSION`).
    Explosive,
    /// A flashbang (its `weapons/flashbang-1.wav` / `-2.wav`).
    Flashbang,
    /// The bomb (`CGrenade::Explode2`'s first `TE_SPRITE`): where the planted bomb was.
    Bomb,
}

/// A hit that drew blood, which a plugin shows its own way ([`crate::Takeover::Blood`]): where
/// the bullet hit (`TE_BLOODSPRITE`'s origin, the server's trace end on the player), where it
/// came from (the shot's start, when one of the bullets fired lately passes through the hit),
/// the feet of the player hit (the one whose box holds it, when one does) and whether the view
/// looks out of them, `UTIL_BloodDrips`' scale (in multiplayer `clamp(2 × damage / 10, 3, 16)`,
/// the damage before armour) and whether it was the head (a `TE_BLOODSTREAM` with it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bleed {
    pub origin: [f32; 3],
    pub from: Option<[f32; 3]>,
    pub feet: Option<[f32; 3]>,
    pub viewed: bool,
    pub scale: u8,
    pub headshot: bool,
}

/// A grenade's detonation a plugin draws its own way ([`crate::Takeover::GrenadeExplosions`]):
/// what, where (the grenade's origin), the texture type of the ground under it
/// (`PM_FindTextureType`'s, 0 when there is none near) and whether it is in water.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Detonation {
    pub grenade: Grenade,
    pub origin: [f32; 3],
    pub ground: u8,
    pub in_water: bool,
}

/// A muzzle flash another model than the view model fired this frame (events 5001–5031), when a
/// plugin draws them ([`crate::Takeover::WorldFlashes`]): the entity, where (its attachment), its
/// angles, and the model it holds (`weaponmodel`'s path: a player's `p_` model).
#[derive(Debug, Clone, PartialEq)]
pub struct WorldFlash {
    pub entity: i32,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub weapon: String,
}

/// A bullet's impact on the world a plugin places its decal for ([`crate::Takeover::ImpactDecals`]):
/// where, the surface's normal, its texture type (`PM_FindTextureType`'s `C`, `M`, …).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Impact {
    pub origin: [f32; 3],
    pub normal: [f32; 3],
    pub texture_type: u8,
}

/// A smoke grenade's detonation a plugin draws the smoke of ([`crate::Takeover::GrenadeSmokes`]):
/// where, and the client's time then.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Smoke {
    pub origin: [f32; 3],
    pub time: f64,
}

/// The view a view model hangs from and what of the player moves it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewMotion {
    /// The view's place and angles (`refdef.vieworg` / `viewangles`: the punch the view turns
    /// by and the shake in, the engine's gun bob out), the angles aimed (`cl.viewangles`), and
    /// the punch ([`crate::Plugin::view_punch`]'s), which the engine's view model does not
    /// follow.
    pub eye: [f32; 3],
    pub eye_angles: [f32; 3],
    pub aim: [f32; 3],
    pub punch: [f32; 3],
    /// The player's place, velocity, on the ground or not, on a ladder or not (the predicted
    /// `MOVETYPE_FLY`), and top speed (`clientdata.maxspeed`); of the player watched through
    /// their eyes, as the server tells them (its client data is theirs then) or, on an HLTV
    /// connection, as their entity moves.
    pub origin: [f32; 3],
    pub velocity: [f32; 3],
    pub onground: bool,
    pub ladder: bool,
    pub maxspeed: f32,
    /// Zoomed in (`clientdata.fov` under 90).
    pub zoomed: bool,
    /// The weapon held (`m_iId`), and whether its burst mode is on when it has one (Glock,
    /// FAMAS).
    pub weapon: i32,
    pub burst: Option<bool>,
    /// The frame's time step.
    pub frametime: f32,
}

/// A player model the engine is about to draw (a player's or a corpse's, with no glow shell):
/// whole, or faded by a render mode (a server's semiclip fading the players near the view).
pub struct PlayerModel<'a> {
    /// The player it is drawn as, and their team (`TeamInfo`: 1 T, 2 CT, else none).
    pub player: usize,
    pub team: i32,
    /// The engine's model and its bones as the engine posed them, in the world.
    pub model: &'a StudioModel,
    pub bones: &'a [Mat3x4],
    pub light: StudioLight,
    /// The player the view looks out of, whom the engine does not draw (shown to the plugins
    /// that asked: [`crate::Takeover::UnseenBody`]).
    pub unseen: bool,
    /// How opaque the engine draws it: 1 whole, else its render mode's `r_blend` (the render
    /// amount / 255; 0 not seen at all).
    pub opacity: f32,
}

/// Another studio model the engine is about to draw with no glow shell: a gun in a player's
/// hands (`p_ak47.mdl`, merged onto the player's bones; faded with its player), an entity's
/// drawn whole (a gun on the ground, `w_ak47.mdl`; a grenade in flight; the planted bomb).
pub struct StudioProp<'a> {
    /// The engine's model and its bones as the engine posed them, in the world.
    pub model: &'a StudioModel,
    pub bones: &'a [Mat3x4],
    pub light: StudioLight,
    /// The player holding it ([`PlayerModel::player`]), for a gun in a player's hands.
    pub held_by: Option<usize>,
    /// In the hands of the player the view looks out of ([`PlayerModel::unseen`]).
    pub unseen: bool,
    /// How opaque the engine draws it ([`PlayerModel::opacity`]).
    pub opacity: f32,
}

/// The frame the engine is about to draw, shown to every plugin in turn: each sees what those
/// before it took.
pub struct RenderFrame<'a> {
    /// The rendered view and its viewport (the world's projection).
    pub view: &'a View,
    pub width: u32,
    pub height: u32,
    /// `cl.time`: the game's clock, which the engine keeps pulling toward the server's (some
    /// milliseconds of a frame, or all at once past `cl_clockreset`) — on a connection whose
    /// delay varies it runs, for frames on end, at anything from a tenth to twice the frames'
    /// pace, and now and then back. What the server's world is placed by.
    pub time: f64,
    /// `realtime`: the frames' own steps added up, which never stalls, skips or runs back.
    /// What moves on the local player's screen alone goes by it (their view model's motion
    /// and animation, the particles), or it moves as unevenly as `time` runs.
    pub realtime: f64,
    /// The players' (and corpses') models drawn whole, and the local player
    /// ([`PlayerModel::player`]'s numbering).
    pub players: &'a [PlayerModel<'a>],
    pub local_player: usize,
    /// The other studio models drawn whole ([`RenderFrame::set_props`]).
    pub props: &'a [StudioProp<'a>],
    /// The brush entities (doors, walls, water) the engine is about to draw.
    pub brushes: &'a [BrushInstance],
    /// The map's weather (`CEnvironment`'s `m_iWeatherType`): 1 rain, 2 snow, else none.
    pub weather: i32,
    /// The world's muzzle flashes this frame, when a plugin draws them.
    pub flashes: &'a [WorldFlash],
    /// The bullets' impacts on the world since the last frame, and whether the decals were
    /// all removed (`EV_RemoveAllDecals`) before them, when a plugin places their decals.
    pub impacts: &'a [Impact],
    pub decals_removed: bool,
    /// The smoke grenades' detonations since the last frame, when a plugin draws their smokes.
    pub smokes: &'a [Smoke],
    /// The sniper scope, while the HUD shows it.
    pub scope: Option<Scope>,
    /// The local player's gun as it aims this frame, while the view looks out of them.
    pub aim: Option<Aim>,
    /// The grenades' detonations since the last frame, when a plugin draws them.
    pub detonations: &'a [Detonation],
    /// The hits that drew blood since the last frame, when a plugin shows the blood.
    pub bleeds: &'a [Bleed],
    /// A flashbang's blinding of the view, when a plugin draws it.
    pub flash: Option<Flash>,
    /// The view model, with the plugin that named its stand-in.
    view_model: Option<(usize, ViewModel<'a>)>,
    /// The plugin asked now: its place among the plugins.
    pub(crate) plugin: usize,
    claims: Claims,
}

/// What the plugins took of a frame (the engine leaves it out) and drew at its stages.
#[derive(Debug, Default)]
pub struct Claims {
    /// The world's surfaces (the engine's decals still go over them).
    pub world: bool,
    pub view_model: bool,
    /// One per player model.
    pub players: Vec<bool>,
    /// One per other studio model ([`RenderFrame::props`]).
    pub props: Vec<bool>,
    /// One per brush entity: its surfaces (the engine's decals still go over them).
    pub brushes: Vec<bool>,
    /// The draws, each at its stage, in the order they were added.
    pub layers: Vec<(Stage, Arc<dyn LayerDraw>)>,
    /// The layers' high-range resolve ([`gs_render::Scene::hdr`]), when a plugin draws them so.
    pub hdr: Option<Arc<dyn gs_render::HdrResolve>>,
    /// Plain triangles (vertex colours, no texture) the engine draws with its beams
    /// ([`RenderFrame::triangles`]).
    pub triangles: Vec<(gs_render::EffectBlend, Vec<gs_render::studio::StudioVertex>)>,
}

impl<'a> RenderFrame<'a> {
    /// The frame with the engine's view model (and the plugin that named its stand-in), its
    /// player models and its brush entities.
    pub fn new(
        view: &'a View,
        (width, height): (u32, u32),
        time: f64,
        view_model: Option<(usize, ViewModel<'a>)>,
        players: &'a [PlayerModel<'a>],
        brushes: &'a [BrushInstance],
    ) -> RenderFrame<'a> {
        let claims = Claims {
            players: vec![false; players.len()],
            brushes: vec![false; brushes.len()],
            ..Claims::default()
        };
        RenderFrame {
            view,
            width,
            height,
            time,
            realtime: time,
            players,
            local_player: 0,
            props: &[],
            brushes,
            weather: 0,
            flashes: &[],
            impacts: &[],
            decals_removed: false,
            smokes: &[],
            scope: None,
            aim: None,
            detonations: &[],
            bleeds: &[],
            flash: None,
            view_model,
            plugin: 0,
            claims,
        }
    }

    /// The view model, to the plugin that named its stand-in; `None` to the others, and when
    /// there is none.
    pub fn view_model(&self) -> Option<&ViewModel<'a>> {
        self.view_model
            .as_ref()
            .filter(|(owner, _)| *owner == self.plugin)
            .map(|(_, v)| v)
    }

    /// The engine leaves its view model out (for the plugin it is shown to).
    pub fn take_view_model(&mut self) {
        if self.view_model().is_some() {
            self.claims.view_model = true;
        }
    }

    /// The engine leaves player model `i` out.
    pub fn take_player(&mut self, i: usize) {
        if let Some(taken) = self.claims.players.get_mut(i) {
            *taken = true;
        }
    }

    /// The frame's other studio models, for the plugins to take.
    pub fn set_props(&mut self, props: &'a [StudioProp<'a>]) {
        self.props = props;
        self.claims.props = vec![false; props.len()];
    }

    /// The engine leaves studio model `i` of [`RenderFrame::props`] out.
    pub fn take_prop(&mut self, i: usize) {
        if let Some(taken) = self.claims.props.get_mut(i) {
            *taken = true;
        }
    }

    /// A plugin took studio model `i` of [`RenderFrame::props`] already.
    pub fn prop_taken(&self, i: usize) -> bool {
        self.claims.props.get(i).copied().unwrap_or(false)
    }

    /// A plugin took player model `i` already.
    pub fn player_taken(&self, i: usize) -> bool {
        self.claims.players.get(i).copied().unwrap_or(false)
    }

    /// The engine leaves brush entity `i`'s surfaces out (its decals stay).
    pub fn take_brush(&mut self, i: usize) {
        if let Some(taken) = self.claims.brushes.get_mut(i) {
            *taken = true;
        }
    }

    /// The engine leaves the world's surfaces out: the plugin draws them ([`Stage::World`],
    /// from [`gs_render::Renderer::world_surfaces`]); the engine's decals go over them.
    pub fn take_world(&mut self) {
        self.claims.world = true;
    }

    pub fn world_taken(&self) -> bool {
        self.claims.world
    }

    /// A draw at a stage of the frame's pass, after those added before it.
    /// Triangles (a list, three vertices each) the engine draws with its beams and tracers:
    /// in the world's depth, coloured by their vertices (no texture: the `uv`s are let be),
    /// blended `blend` (additive: a glow).
    pub fn triangles(
        &mut self,
        blend: gs_render::EffectBlend,
        vertices: Vec<gs_render::studio::StudioVertex>,
    ) {
        if !vertices.is_empty() {
            self.claims.triangles.push((blend, vertices));
        }
    }

    pub fn draw(&mut self, stage: Stage, layer: Arc<dyn LayerDraw>) {
        self.claims.layers.push((stage, layer));
    }

    /// The layers go into a high-range target of their own, resolved into the frame by
    /// `resolve` before the engine draws ([`gs_render::Scene::hdr`]).
    pub fn draw_in_high_range(&mut self, resolve: Arc<dyn gs_render::HdrResolve>) {
        self.claims.hdr = Some(resolve);
    }

    /// What the plugins took and drew.
    pub fn finish(self) -> Claims {
        self.claims
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view_model(model: &str) -> ViewModel<'_> {
        ViewModel {
            model,
            origin: [0.0; 3],
            angles: [0.0; 3],
            motion: ViewMotion::default(),
            light: StudioLight::FULLBRIGHT,
            action: None,
            action_age: 0.0,
            silenced: true,
            mirrored: false,
            own: true,
            team: 2,
            ammo: None,
            busy_for: None,
            flashes: &[],
            shells: 0,
        }
    }

    #[test]
    fn only_the_plugin_that_named_the_stand_in_sees_and_takes_the_view_model() {
        let view = View::new(glam::Vec3::ZERO, glam::Vec3::ZERO);
        let mut frame = RenderFrame::new(
            &view,
            (640, 480),
            0.0,
            Some((1, view_model("models/v_ak47.mdl"))),
            &[],
            &[],
        );
        frame.plugin = 0;
        assert!(frame.view_model().is_none());
        frame.take_view_model();
        frame.plugin = 1;
        assert_eq!(
            frame.view_model().map(|v| v.model),
            Some("models/v_ak47.mdl")
        );
        assert!(!frame.claims.view_model, "another plugin's take is ignored");
        frame.take_view_model();
        assert!(frame.finish().view_model);
    }
}
