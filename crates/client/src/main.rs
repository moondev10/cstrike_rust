//! The game ([`game`], the `cstrike-game` crate) as an executable: the only place that names the
//! plugins built in ([`cs_plugin::Plugin`]). None are built in here.

use cs_plugin::Plugins;

/// The plugins that run this session, in the order their hooks run and their pause-menu panels
/// stack.
fn plugins() -> Plugins {
    Plugins::new(Vec::new())
}

fn main() -> anyhow::Result<()> {
    game::run(plugins)
}
