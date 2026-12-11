#[cfg(feature = "chat")]
pub mod chat;
pub mod deviantart;
pub mod iqdb;
pub mod latency;
pub mod leave;
pub mod lol;
pub mod nekos;
pub mod ping;
pub mod quizizz;
pub mod r6tracker;
pub mod rule34;
pub mod sauce_nao;
pub mod stop;
pub mod system;
pub mod tic_tac_toe;
pub mod tiktok_embed;
pub mod urban;
pub mod uwuify;
pub mod vaporwave;
pub mod xkcd;
pub mod yodaspeak;
pub mod zalgo;
pub mod shell;

#[cfg(feature = "chat")]
pub use self::chat::chat;
pub use self::{
    deviantart::deviantart,
    iqdb::iqdb,
    latency::latency,
    leave::leave,
    lol::lol,
    nekos::nekos,
    ping::ping,
    quizizz::quizizz,
    r6tracker::r6tracker,
    rule34::rule34,
    sauce_nao::sauce_nao,
    stop::stop,
    system::system,
    tic_tac_toe::tic_tac_toe,
    tiktok_embed::tiktok_embed,
    urban::urban,
    uwuify::uwuify,
    vaporwave::vaporwave,
    xkcd::xkcd,
    yodaspeak::yodaspeak,
    zalgo::zalgo,
    shell::shell,
};
