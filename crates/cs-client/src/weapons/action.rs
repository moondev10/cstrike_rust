//! What the held weapon does, for whoever shows it another way than by the view model's own
//! sequences: the weapon code names what it starts where it knows more than the sequence it
//! sends says (the knife's swing and stab send the same sequences hit or miss), and a sequence
//! the weapon code did not start here (the server's `svc_weaponanim`, an event's, another
//! player's view) is told by its label in the stock view models.

/// What a view model animation the weapon code starts is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponAction {
    Idle,
    /// `DefaultDeploy`.
    Deploy,
    /// A shot.
    Fire,
    /// `CKnife::Swing`: whether its trace hit (`None`: not traced here).
    Slash { hit: Option<bool> },
    /// `CKnife::Stab`.
    Stab { hit: bool },
    /// `DefaultReload`: a magazine.
    Reload,
    /// A shotgun's reload: its start, a shell, its end.
    ReloadStart,
    ReloadInsert,
    ReloadEnd,
    /// The silencer going on, coming off.
    SilencerOn,
    SilencerOff,
    /// A grenade's pin pulled, its throw.
    PinPull,
    Throw,
    /// The C4's buttons pressed.
    C4Arm,
    /// Anything else (a shield's raise, the C4's drop).
    Other,
}

impl WeaponAction {
    /// What the stock view models' sequence `label` shows.
    pub fn of_sequence(label: &str) -> Self {
        let l = label.to_ascii_lowercase();
        match l.as_str() {
            l if l.starts_with("idle") => Self::Idle,
            "deploy" => Self::Deploy,
            l if l.starts_with("draw") => Self::Deploy,
            "start_reload" => Self::ReloadStart,
            "insert" => Self::ReloadInsert,
            "after_reload" => Self::ReloadEnd,
            l if l.starts_with("reload") => Self::Reload,
            "add_silencer" => Self::SilencerOn,
            "detach_silencer" => Self::SilencerOff,
            l if l.starts_with("shoot") => Self::Fire,
            "pullpin" => Self::PinPull,
            "throw" => Self::Throw,
            "pressbutton" => Self::C4Arm,
            // The swing's sequences, hit or miss (`KNIFE_MIDATTACK1HIT`, `…2HIT`); the knife's
            // `slash` sequences (`KNIFE_ATTACK1HIT`, `…2HIT`) no weapon code sends.
            "midslash1" | "midslash2" | "slash1" | "slash2" => Self::Slash { hit: None },
            "stab" => Self::Stab { hit: true },
            "stab_miss" => Self::Stab { hit: false },
            _ => Self::Other,
        }
    }
}

/// Whether the stock view models' sequence `label` shows the gun with its silencer on once it
/// has played: not the `…_unsil` ones, nor the silencer coming off.
pub fn silenced_after(label: &str) -> bool {
    let l = label.to_ascii_lowercase();
    !(l.ends_with("_unsil") || l == "detach_silencer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stock_sequences_tell_their_actions() {
        use WeaponAction as A;
        assert_eq!(A::of_sequence("idle1"), A::Idle);
        assert_eq!(A::of_sequence("draw_unsil"), A::Deploy);
        assert_eq!(A::of_sequence("shoot2_unsil"), A::Fire);
        assert_eq!(A::of_sequence("midslash2"), A::Slash { hit: None }, "the swing's sequence does not say whether it hit");
        assert_eq!((A::of_sequence("stab"), A::of_sequence("stab_miss")), (A::Stab { hit: true }, A::Stab { hit: false }));
        assert_eq!((A::of_sequence("start_reload"), A::of_sequence("insert"), A::of_sequence("after_reload")), (A::ReloadStart, A::ReloadInsert, A::ReloadEnd));
        assert_eq!(A::of_sequence("reload_unsil"), A::Reload);
        assert!(!silenced_after("reload_unsil") && !silenced_after("detach_silencer") && silenced_after("add_silencer") && silenced_after("reload"));
    }
}
