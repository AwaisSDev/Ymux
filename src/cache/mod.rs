//! Prompt caching, brought over from the Codeply harness and Haze.
//!
//! - `usage`: token accounting, prices, the cache-health check.
//! - `optimize`: the harness's breakpoint layout for cache-unaware bodies.
//! - `proxy`: the per-pane Anthropic proxy that measures and applies them.

pub mod optimize;
pub mod proxy;
pub mod usage;
