//! Run with `cargo run -p sinomo-ui --example crt --release`.
//! The monitor widget and both shaders live in `crt_monitor/mod.rs`.

mod crt_monitor;

use sui::prelude::*;

fn main() -> Result<()> {
    App::new()
        .window(
            Window::new("Vector / 80")
                .initial_size(crt_monitor::SIZE)
                .root(crt_monitor::build_monitor(20., 36.)),
        )
        .run()
}
