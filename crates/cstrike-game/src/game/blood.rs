//! The blood of hits for a plugin that shows it its own way ([`cs_plugin::Takeover::Blood`]):
//! the server's `TE_BLOODSPRITE` (`UTIL_BloodDrips` from `CBasePlayer::TraceAttack`'s
//! `SpawnBlood`, at the trace's end on the player hit) tells where and about how hard, its
//! `TE_BLOODSTREAM` (`BloodSplat`, only for the head) that it was the head; neither says where
//! the shot came from. The client fires every bullet itself (`EV_HLDM_FireBullets`, the
//! server's spread in the event), so the shot is the bullet of late whose line passes through
//! the hit. The server's message comes as its shot's event does, or, for the local player's
//! own predicted shots, a round trip after: a hit waits a little for its shot.

use gs_protocol::messages::TempEntity;

use super::Running;

/// `BloodSplat`'s stream colour: the head's.
const HEAD_STREAM: u8 = 223;
/// How long a bullet fired is kept to be matched (the local player's own come a round trip
/// before their blood), and how long a hit waits for its bullet.
const SHOT_KEPT: f64 = 1.0;
const HIT_WAITS: f64 = 0.25;
/// How far off a bullet's line a hit may be: the server's trace end, sent as coordinates of
/// an eighth of a unit [INFERENCE: a margin for the coordinates' rounding and the shooter's
/// origin as the event carries it].
const ON_LINE: f32 = 4.0;
/// A player's box about their origin (`VEC_HULL_MIN`/`MAX`, and ducked `VEC_DUCK_HULL_*`).
const HULL: [f32; 2] = [16.0, 36.0];
const DUCKED: f32 = 18.0;
/// How far outside its box a hit is still that player's (the server places the player as the
/// shooter saw them, the client as it last heard) [INFERENCE].
const BOX_SLACK: f32 = 16.0;

/// A hit heard and not yet handed on.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bleeding {
    origin: [f32; 3],
    scale: u8,
    headshot: bool,
    heard: f64,
}

/// A bullet fired: from where to where, and when (`realtime`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Shot {
    pub src: [f32; 3],
    pub end: [f32; 3],
    pub fired: f64,
}

impl Running {
    /// `te` as the engine still shows it where a plugin shows the blood: its blood sprites
    /// and streams not at all (the hits noted), nor its blood decals while the plugin places
    /// the world's.
    pub(super) fn blood(&mut self, te: TempEntity) -> Option<TempEntity> {
        use TempEntity as T;
        if !self.plugins.takes(cs_plugin::Takeover::Blood) {
            return Some(te);
        }
        match te {
            T::BloodSprite { origin, scale, .. } => {
                let headshot = self.head_stream.take().is_some_and(|(at, heard)| at == origin && self.realtime - heard < HIT_WAITS);
                self.bleeding.push(Bleeding { origin, scale, headshot, heard: self.realtime });
                None
            }
            T::BloodStream { origin, color, .. } => {
                if color == HEAD_STREAM {
                    self.head_stream = Some((origin, self.realtime));
                }
                None
            }
            T::Blood { .. } => None,
            T::Decal { texture, .. } | T::WorldDecal { texture, .. } if self.plugins.takes(cs_plugin::Takeover::ImpactDecals) && self.is_blood_decal(texture) => None,
            other => Some(other),
        }
    }

    /// Decal `texture` is one of blood (`{blood…`, `{bigblood…`, `{yblood…`).
    fn is_blood_decal(&self, texture: u16) -> bool {
        self.client.level().decals.get(usize::from(texture)).and_then(Option::as_deref).is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            name.starts_with('{') && name.contains("blood")
        })
    }

    /// The bullets fired this frame kept, and the hits that found their shot (or waited long
    /// enough) handed on as [`cs_plugin::Bleed`]s; `viewed` is the player the view looks out
    /// of (0: none).
    pub(super) fn bleeds(&mut self, bullets: &[([f32; 3], [f32; 3])], viewed: usize) {
        let now = self.realtime;
        self.bullets.retain(|s| now - s.fired < SHOT_KEPT);
        self.bullets.extend(bullets.iter().map(|&(src, end)| Shot { src, end, fired: now }));
        let mut waiting = Vec::new();
        for b in std::mem::take(&mut self.bleeding) {
            let from = shot_through(b.origin, &self.bullets);
            if from.is_none() && now - b.heard < HIT_WAITS {
                waiting.push(b);
                continue;
            }
            let hit = self.player_hit(b.origin);
            self.bleeds.push(cs_plugin::Bleed { origin: b.origin, from, feet: hit.map(|(_, feet)| feet), viewed: hit.is_some_and(|(i, _)| i == viewed), scale: b.scale, headshot: b.headshot });
        }
        self.bleeding = waiting;
    }

    /// The player whose box holds `at` (the nearest such), with their feet.
    fn player_hit(&self, at: [f32; 3]) -> Option<(usize, [f32; 3])> {
        let clients = usize::from(self.client.protocol().maxclients);
        (1..=clients)
            .filter_map(|i| self.client.entities().get(i).filter(|e| e.curstate.modelindex() != 0).map(|e| (i, e)))
            .filter_map(|(i, e)| {
                let half = if e.curstate.usehull() == 1 { DUCKED } else { HULL[1] };
                let o = e.origin;
                let (dx, dy, dz) = ((at[0] - o[0]).abs(), (at[1] - o[1]).abs(), (at[2] - o[2]).abs());
                (dx <= HULL[0] + BOX_SLACK && dy <= HULL[0] + BOX_SLACK && dz <= half + BOX_SLACK).then(|| (dx * dx + dy * dy, (i, [o[0], o[1], o[2] - half])))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, hit)| hit)
    }
}

/// The start of the bullet, of `shots`, whose line passes nearest `at` (within [`ON_LINE`],
/// between its ends).
fn shot_through(at: [f32; 3], shots: &[Shot]) -> Option<[f32; 3]> {
    shots
        .iter()
        .filter_map(|s| {
            let d = [0, 1, 2].map(|k| s.end[k] - s.src[k]);
            let len2 = d.iter().map(|c| c * c).sum::<f32>();
            if len2 <= 0.0 {
                return None;
            }
            let t = (0..3).map(|k| (at[k] - s.src[k]) * d[k]).sum::<f32>() / len2;
            if !(0.0..=1.0).contains(&t) {
                return None;
            }
            let off = (0..3).map(|k| (at[k] - (s.src[k] + d[k] * t)).powi(2)).sum::<f32>().sqrt();
            (off <= ON_LINE).then_some((off, s.src))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, src)| src)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_is_the_bullet_s_whose_line_passes_through_it() {
        let shot = |src: [f32; 3], end: [f32; 3]| Shot { src, end, fired: 0.0 };
        let shots = [shot([0.0, 0.0, 64.0], [8192.0, 0.0, 64.0]), shot([0.0, 500.0, 64.0], [8192.0, 500.0, 64.0])];
        // On the second's line, a little off it: the second's.
        assert_eq!(shot_through([1000.0, 501.5, 63.0], &shots), Some([0.0, 500.0, 64.0]));
        // Off every line, or behind a shooter: none.
        assert_eq!(shot_through([1000.0, 250.0, 64.0], &shots), None);
        assert_eq!(shot_through([-100.0, 0.0, 64.0], &shots), None);
    }
}
