#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]
#![allow(
    clippy::redundant_pub_crate,
    reason = "`unreachable_pub` is denied workspace-wide, so items in this binary's private modules cannot be `pub`"
)]
#![allow(
    clippy::large_types_passed_by_value,
    reason = "`Theme` is a 17-colour Copy token set; passing it by value keeps view code free of borrow noise and costs one memcpy"
)]

//! Tally's desktop shell: a thin GPUI layer over the core view model.

mod app;
mod details;
mod drag;
#[expect(
    dead_code,
    reason = "string conversion call sites arrive in the following pt-BR tasks; remove with the last one"
)]
mod i18n;
mod markdown;
mod startup;
mod ui;
mod view_model;

fn main() {
    i18n::init(tally_platform::locale::preferred_language());
    let started = std::time::Instant::now();
    match app::TallyApp::load(started) {
        Ok(tally) => app::run(tally),
        Err(error) => {
            eprintln!("tally: {error}");
            eprintln!("tally: {}", error.recovery);
            app::run_startup_error(error);
        }
    }
}
