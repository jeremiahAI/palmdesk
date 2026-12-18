#[cfg(windows)]
pub mod decode;
pub mod discovery;
#[cfg(windows)]
pub mod ffmpeg;
pub mod gestures;
pub mod groups;
pub mod host_menus;
pub mod hosts;
pub mod identity;
pub mod input;
pub mod keymap;
#[cfg(any(windows, test))]
pub mod aac;
pub mod mp4;
pub mod pair;
pub mod pen;
pub mod recording;
pub mod session;
pub mod stream_settings;
pub mod text_size;
pub mod video;

#[cfg(windows)]
pub mod gui;
pub mod interaction;
pub mod zoom;

pub mod address;
pub mod instance;

pub mod runtime;

pub mod options;

pub mod design;
pub mod desktop;
pub mod reconnect;
pub mod sound;
pub mod transfer;
pub mod clipboard;
pub mod secrets;
#[cfg(windows)]
pub mod audio_out;
pub mod source_picker;
pub mod link_status;

pub mod preview;
pub mod qr;
