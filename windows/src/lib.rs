pub use sill_core::{annexb, pairing, payloads, tls, wire};
pub mod activity;
pub mod audio;
#[cfg(windows)]
pub mod audio_capture;
pub mod audio_encoder;
pub mod clip_image;
pub mod door;
#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod catalog;
#[cfg(windows)]
pub mod encoder;
pub mod file_hub;
pub mod files;
pub mod identity;
#[cfg(windows)]
pub mod input;
pub mod input_policy;
pub mod launch;
pub mod media_clock;
pub mod pen;
pub mod pinch;
pub mod privacy;
#[cfg(windows)]
pub mod curtain;
pub mod recording;
pub mod session;
#[cfg(windows)]
pub mod sizer;
pub mod stage2;
#[cfg(windows)]
pub mod synthetic;
pub mod video_policy;
pub mod window_policy;

pub fn host_addresses() -> Vec<String> {
    let lines = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !a.is_loopback())
        .map(|a| a.ip().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    crate::stage2::usable_addresses(&lines)
}

/// This PC's own IP addresses, for judging where a connection comes from.
pub fn own_ips() -> Vec<std::net::IpAddr> {
    if_addrs::get_if_addrs().unwrap_or_default().iter().map(|a| a.ip()).collect()
}
/// This PC's stable global IPv6 address (2000::/3) for the internet switch, on an adapter that is up. Windows keeps
/// a temporary (privacy) address only up to a week and makes a new one daily, so of the global ones the address it
/// keeps longest is the stable one; ties go to the lowest.
#[cfg(windows)]
pub fn stable_ipv6() -> Option<std::net::Ipv6Addr> {
    use windows::Win32::{
        NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
        Networking::WinSock::{AF_INET6, IpSuffixOriginRandom, SOCKADDR_IN6},
    };
    let mut size = 16 * 1024u32;
    let mut buffer = vec![0u64; size as usize / 8];
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut status = unsafe {
        GetAdaptersAddresses(AF_INET6.0 as u32, flags, None, Some(buffer.as_mut_ptr().cast()), &mut size)
    };
    if status == 111 {
        // ERROR_BUFFER_OVERFLOW: `size` now says how much.
        buffer = vec![0u64; size as usize / 8 + 1];
        status = unsafe {
            GetAdaptersAddresses(AF_INET6.0 as u32, flags, None, Some(buffer.as_mut_ptr().cast()), &mut size)
        };
    }
    if status != 0 {
        return None;
    }
    let mut best: Option<(u32, std::net::Ipv6Addr)> = None;
    let mut adapter = buffer.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !adapter.is_null() {
        let a = unsafe { &*adapter };
        if a.OperStatus == IfOperStatusUp {
            let mut unicast = a.FirstUnicastAddress;
            while !unicast.is_null() {
                let u = unsafe { &*unicast };
                let sockaddr = u.Address.lpSockaddr;
                if !sockaddr.is_null() && unsafe { (*sockaddr).sa_family } == AF_INET6 {
                    let v6 = unsafe { &*(sockaddr as *const SOCKADDR_IN6) };
                    let ip = std::net::Ipv6Addr::from(unsafe { v6.sin6_addr.u.Byte });
                    // Temporary (privacy) addresses have a random suffix; skip them even when their lifetime ties.
                    if (ip.segments()[0] & 0xe000) == 0x2000
                        && u.SuffixOrigin != IpSuffixOriginRandom
                        && best.is_none_or(|(life, b)| u.ValidLifetime > life || (u.ValidLifetime == life && ip < b))
                    {
                        best = Some((u.ValidLifetime, ip));
                    }
                }
                unicast = u.Next;
            }
        }
        adapter = a.Next;
    }
    best.map(|(_, ip)| ip)
}
#[cfg(not(windows))]
pub fn stable_ipv6() -> Option<std::net::Ipv6Addr> {
    None
}

#[cfg(windows)]
pub mod apps;
#[cfg(windows)]
pub mod clipboard_windows;
#[cfg(windows)]
pub mod cursor;
#[cfg(windows)]
pub mod displays;
#[cfg(windows)]
pub mod features;
#[cfg(windows)]
pub mod menus;
#[cfg(windows)]
pub mod platform_window;
#[cfg(windows)]
pub mod pointer;
#[cfg(windows)]
pub mod text_focus;
#[cfg(windows)]
pub mod settings_window;
#[cfg(windows)]
pub mod tray;
#[cfg(windows)]
pub mod uia;

#[cfg(windows)]
pub mod discovery;

#[cfg(windows)]
pub mod uia_menus;

pub mod install;
pub mod service;
pub mod update;
pub mod vdd;

#[cfg(windows)]
pub mod virtual_stage;

pub mod lock_policy;
#[cfg(windows)]
pub mod secure;
pub mod secure_policy;
pub mod secure_protocol;
#[cfg(windows)]
pub mod session_lock;

#[cfg(windows)]
pub mod secure_capture;
