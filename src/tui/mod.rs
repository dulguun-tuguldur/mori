// ABOUTME: Interactive terminal UI: pure state machine (app), rendering (view, theme), event loop (run).
// ABOUTME: Only run touches the terminal and filesystem; app and view are fully unit-testable.

pub mod app;
pub mod run;
pub mod theme;
pub mod view;
