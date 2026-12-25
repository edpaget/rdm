//! Reaching a service on this machine, and none but that.
//!
//! What is sent to such a service crosses no network and is not encrypted, so
//! nothing may carry it elsewhere. [`address`] accepts only a URL that names
//! this machine, and [`client`] makes a client that stays there: it asks no
//! resolver what `localhost` is, uses no proxy of the environment and follows
//! no redirect. One without the other is not enough.
//!
//! The service itself can still pass on what it is sent. Nothing here can tell.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::{Client, ClientBuilder, Url, redirect};

/// The name this machine may go by.
const LOCALHOST: &str = "localhost";

/// Why a text is no address of a service on this machine. None repeats the
/// text, which may hold a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidAddress {
    /// It is no URL with a host.
    NotAUrl,
    /// The URL's scheme is not `http`.
    NotHttp,
    /// The URL's host is not this machine.
    NotLoopback,
    /// The URL holds a user or a password.
    UserInfo,
    /// The URL holds a fragment, which is never sent.
    Fragment,
}

impl fmt::Display for InvalidAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InvalidAddress::NotAUrl => "it is not a URL such as `http://127.0.0.1:9000`",
            InvalidAddress::NotHttp => "its scheme must be `http`",
            InvalidAddress::NotLoopback => {
                "its host must be `localhost` or a loopback address such as `127.0.0.1`"
            }
            InvalidAddress::UserInfo => "it must hold no user and no password",
            InvalidAddress::Fragment => "it must hold no fragment (`#`)",
        })
    }
}

impl std::error::Error for InvalidAddress {}

/// Reads the URL of a service on this machine: `http`, on `localhost` or a
/// loopback address, without a user, a password or a fragment.
///
/// ```
/// use rdm_server::loopback::{InvalidAddress, address};
///
/// assert!(address("http://localhost:9000/authorize").is_ok());
/// assert_eq!(address("http://127.0.0.1.example.test"), Err(InvalidAddress::NotLoopback));
/// ```
///
/// # Errors
///
/// The first of these that holds: [`InvalidAddress::NotAUrl`],
/// [`InvalidAddress::NotHttp`], [`InvalidAddress::NotLoopback`],
/// [`InvalidAddress::UserInfo`] and [`InvalidAddress::Fragment`].
// docs/specs/server/authorization-hook.md#what-it-is-sent: which addresses a
// hook may have.
pub fn address(url: &str) -> Result<Url, InvalidAddress> {
    let url = Url::parse(url).map_err(|_| InvalidAddress::NotAUrl)?;
    let host = url.host_str().ok_or(InvalidAddress::NotAUrl)?;
    if url.scheme() != "http" {
        return Err(InvalidAddress::NotHttp);
    }
    let ip = host.trim_start_matches('[').trim_end_matches(']');
    let loopback = ip.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    if host != LOCALHOST && !loopback {
        return Err(InvalidAddress::NotLoopback);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(InvalidAddress::UserInfo);
    }
    if url.fragment().is_some() {
        return Err(InvalidAddress::Fragment);
    }
    Ok(url)
}

/// The settings of a client for an [`address`] on this machine. `localhost` is
/// always `127.0.0.1` or `::1`: no resolver is asked. No proxy of the
/// environment applies, and no redirect is followed. The caller adds a time
/// limit.
// docs/specs/server/authorization-hook.md#what-it-is-sent: no redirect and no
// proxy.
pub fn client() -> ClientBuilder {
    // Port 0 stands for the URL's own.
    let here = [
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
    ];
    Client::builder()
        .no_proxy()
        .redirect(redirect::Policy::none())
        .resolve_to_addrs(LOCALHOST, &here)
        // One kept from before the service restarted would refuse a request
        // for nothing.
        .pool_max_idle_per_host(0)
}
