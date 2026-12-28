#![no_std]

//! Hardware-independent Moon Lamp domain model, persistence format and
//! firmware compatibility rules. No ESP-HAL, radio, flash or GPIO dependency.

pub mod crypto;
pub mod health;
pub mod ota;
pub mod update;
pub mod ota_http;
pub mod security;
pub mod status;
