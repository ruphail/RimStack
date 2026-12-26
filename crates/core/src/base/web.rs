use std::time::Duration;

/// A page, or a file of a few hundred kilobytes.
pub(crate) const ANSWER: Duration = Duration::from_secs(30);
/// A file of some megabytes, or Steam asked about many mods at once.
pub(crate) const FILE: Duration = Duration::from_secs(2 * 60);
pub(crate) const LARGE_FILE: Duration = Duration::from_secs(5 * 60);
pub(crate) const MOST_STEAM_ANSWER: u64 = 64 << 20;

/// The limit covers the whole request, from connecting to the last byte read.
pub(crate) fn agent(limit: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(limit))
        .build()
        .into()
}

pub(crate) fn steam_agent() -> ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| agent(FILE)).clone()
}

/// For steamcommunity.com's pages: a status is answered, not failed.
pub(crate) fn community_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(ANSWER))
        .http_status_as_error(false)
        // Steam's site answers 429 to whatever calls itself "ureq/…" (seen 2026-12-13).
        .user_agent(ureq::config::AutoHeaderValue::None)
        .build()
        .into()
}

pub(crate) fn read_text(
    response: &mut ureq::http::Response<ureq::Body>,
    limit: u64,
) -> Result<String, ureq::Error> {
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_string()
}

pub(crate) fn read_bytes(
    response: &mut ureq::http::Response<ureq::Body>,
    limit: u64,
) -> Result<Vec<u8>, ureq::Error> {
    response.body_mut().with_config().limit(limit).read_to_vec()
}

pub(crate) fn failed(e: ureq::Error) -> crate::base::error::Error {
    crate::base::error::Error::network(crate::said!("the download failed: {}", e))
}

pub(crate) fn steam_failed(e: impl std::fmt::Display) -> crate::base::error::Error {
    crate::base::error::Error::network(crate::said!("Steam request failed ({})", e))
}
