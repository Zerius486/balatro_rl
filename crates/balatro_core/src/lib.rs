//! Balatro 1.0.1o 无界面规则引擎。
//!
//! 模块分为牌型/计分、内容效果、运行状态机与 RNG 四部分。

pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod cards;
pub mod catalog;
pub mod challenge;
pub mod content;
pub mod game;
pub mod poker;
pub mod rng;
pub mod run;
pub mod scoring;
pub mod stake;

#[cfg(test)]
mod tag_tests;
