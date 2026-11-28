//! Pure-Rust CalDAV two-way client (RFC 4791 / RFC 4918) for Nextcloud, Radicale,
//! Fastmail, Baikal, and Apple iCloud.
//!
//! Includes pure-Rust XML request builders, namespace-agnostic WebDAV multistatus
//! parsers, and ETag optimistic concurrency (`If-Match` / `If-None-Match`).

use std::fmt;

use ecclesia_temporal::AbsoluteInstant;
use serde::{Deserialize, Serialize};
use ureq::Agent;
use url::Url;

use crate::ics::{read_bounded_utf8, utc_instant_to_floating};
use crate::net::{
    MAX_RESPONSE_BYTES, NetError, NetworkPolicy, build_http_agent, validate_outbound_url,
    verify_resolved_ips,
};

/// Known CalDAV server presets supported by [`CalDavClient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum CalDavProvider {
    /// Nextcloud / ownCloud SabreDAV endpoint (`/remote.php/dav`).
    Nextcloud,
    /// Radicale lightweight Python CalDAV server.
    Radicale,
    /// Fastmail CalDAV (`https://caldav.fastmail.com`).
    Fastmail,
    /// Baikal PHP SabreDAV server (`/dav.php`).
    Baikal,
    /// Apple iCloud CalDAV (`https://caldav.icloud.com`).
    AppleICloud,
    /// Generic RFC 4791 compliant CalDAV server.
    Generic,
}

impl CalDavProvider {
    /// Returns the conventional discovery path suffix for this server family.
    #[must_use]
    pub const fn default_discovery_path(self) -> &'static str {
        match self {
            Self::Nextcloud => "/remote.php/dav/",
            Self::Radicale => "/",
            Self::Fastmail => "/dav/calendars/",
            Self::Baikal => "/dav.php/",
            Self::AppleICloud => "/.well-known/caldav",
            Self::Generic => "/.well-known/caldav",
        }
    }
}

/// Connection credentials and network policy for a [`CalDavClient`].
///
/// The [`Debug`] implementation redacts [`Self::password`] so credentials never
/// leak into logs or panic messages.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalDavConfig {
    /// Base CalDAV URL (calendar home set or principal endpoint).
    pub base_url: String,
    /// Basic-auth username or account email.
    pub username: String,
    /// Basic-auth password or app-specific password.
    pub password: String,
    /// Outbound SSRF and TLS policy.
    pub network_policy: NetworkPolicy,
}

impl fmt::Debug for CalDavConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalDavConfig")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("password", &"[REDACTED]")
            .field("network_policy", &self.network_policy)
            .finish()
    }
}

/// Discovered CalDAV calendar collection metadata returned by `PROPFIND`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CalendarCollection {
    /// Server-relative or absolute calendar href.
    pub href: String,
    /// Human-readable calendar display name (`DAV:displayname`).
    pub display_name: String,
    /// Collection change tag (`calendarserver.org:getctag`) used for fast delta polling.
    pub ctag: Option<String>,
    /// Whether this collection advertises `VEVENT` support.
    pub supports_events: bool,
    /// Whether this collection advertises `VTODO` support.
    pub supports_todos: bool,
    /// Optional calendar color (`apple.com:calendar-color`), e.g. `"#3B7A57FF"`.
    pub color: Option<String>,
}

/// Single CalDAV calendar object entry returned by `PROPFIND` or `REPORT`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CalendarObject {
    /// Resource href on the CalDAV server.
    pub href: String,
    /// Normalized ETag string (`DAV:getetag`).
    pub etag: Option<String>,
    /// Embedded RFC 5545 `.ics` payload (`urn:ietf:params:xml:ns:caldav:calendar-data`), if requested.
    pub calendar_data: Option<String>,
}

/// Optimistic concurrency precondition applied to a CalDAV `PUT` request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PutPrecondition {
    /// Require the resource not to exist yet (`If-None-Match: *`).
    CreateOnly,
    /// Require the remote ETag to match before overwriting (`If-Match: <etag>`).
    IfMatch(String),
    /// Overwrite unconditionally without an ETag header.
    Unconditional,
}

/// Optimistic concurrency precondition applied to a CalDAV `DELETE` request.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeletePrecondition {
    /// Delete only if the remote ETag still matches (`If-Match: <etag>`).
    IfMatch(String),
    /// Delete unconditionally.
    Unconditional,
}

/// Errors produced by CalDAV configuration, XML parsing, or HTTP sync calls.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CalDavError {
    /// URL violated [`NetworkPolicy`] or was malformed.
    #[error("caldav url rejected: {0}")]
    NetworkPolicy(#[from] NetError),
    /// Constructing an HTTP request or resolving a relative href failed.
    #[error("caldav request error: {0}")]
    Request(String),
    /// Transport failure while contacting the CalDAV server.
    #[error("caldav transport error: {0}")]
    Transport(String),
    /// Server rejected `PUT` or `DELETE` with HTTP 412 Precondition Failed due to ETag mismatch.
    #[error("caldav etag conflict (412 precondition failed) for {href}")]
    PreconditionFailed {
        /// Conflicting resource href.
        href: String,
    },
    /// Server rejected credentials (HTTP 401 or 403).
    #[error("caldav authentication failed with status {status}")]
    Unauthorized {
        /// HTTP status code (`401` or `403`).
        status: u16,
    },
    /// Server returned an unexpected HTTP status code.
    #[error("caldav server returned unexpected status {status}")]
    HttpStatus {
        /// Returned HTTP status code.
        status: u16,
    },
    /// WebDAV multistatus XML was malformed or unreadable.
    #[error("invalid caldav xml response: {0}")]
    XmlParse(String),
    /// Server response exceeded [`MAX_RESPONSE_BYTES`].
    #[error("caldav response exceeded {limit} bytes")]
    ResponseTooLarge {
        /// Configured byte cap.
        limit: u64,
    },
}

/// Builds a WebDAV `PROPFIND` XML body requesting calendar collection discovery
/// metadata (`resourcetype`, `displayname`, `getctag`, supported components, color).
#[must_use]
pub fn build_propfind_calendars_xml() -> String {
    concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        "\n",
        r#"<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:ical="http://apple.com/ns/ical/">"#,
        "\n  <d:prop>\n",
        "    <d:resourcetype/>\n",
        "    <d:displayname/>\n",
        "    <cs:getctag/>\n",
        "    <c:supported-calendar-component-set/>\n",
        "    <ical:calendar-color/>\n",
        "  </d:prop>\n",
        "</d:propfind>\n"
    )
    .to_owned()
}

/// Builds a lightweight WebDAV `PROPFIND` XML body requesting only resource ETags
/// and content types for change detection.
#[must_use]
pub fn build_propfind_etags_xml() -> String {
    concat!(
        r#"<?xml version="1.0" encoding="utf-8"?>"#,
        "\n",
        r#"<d:propfind xmlns:d="DAV:">"#,
        "\n  <d:prop>\n",
        "    <d:getetag/>\n",
        "    <d:getcontenttype/>\n",
        "  </d:prop>\n",
        "</d:propfind>\n"
    )
    .to_owned()
}

/// Builds a CalDAV `REPORT` `calendar-query` XML body fetching `getetag` and
/// `calendar-data` for all `VEVENT` resources overlapping `[start_utc, end_utc]`.
#[must_use]
pub fn build_calendar_query_xml(start_utc: AbsoluteInstant, end_utc: AbsoluteInstant) -> String {
    let start_str = format_caldav_utc(start_utc);
    let end_str = format_caldav_utc(end_utc);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <c:calendar-query xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">\n\
           <d:prop>\n\
             <d:getetag/>\n\
             <c:calendar-data/>\n\
           </d:prop>\n\
           <c:filter>\n\
             <c:comp-filter name=\"VCALENDAR\">\n\
               <c:comp-filter name=\"VEVENT\">\n\
                 <c:time-range start=\"{start_str}\" end=\"{end_str}\"/>\n\
               </c:comp-filter>\n\
             </c:comp-filter>\n\
           </c:filter>\n\
         </c:calendar-query>\n"
    )
}

/// Builds a CalDAV `REPORT` `calendar-multiget` XML body for fetching a specific
/// batch of object hrefs with XML entity escaping.
#[must_use]
pub fn build_calendar_multiget_xml(hrefs: &[&str]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <c:calendar-multiget xmlns:d=\"DAV:\" xmlns:c=\"urn:ietf:params:xml:ns:caldav\">\n\
           <d:prop>\n\
             <d:getetag/>\n\
             <c:calendar-data/>\n\
           </d:prop>\n",
    );
    for href in hrefs {
        xml.push_str("  <d:href>");
        xml.push_str(&escape_xml(href));
        xml.push_str("</d:href>\n");
    }
    xml.push_str("</c:calendar-multiget>\n");
    xml
}

/// Parses a WebDAV `PROPFIND` multistatus XML response into discovered
/// [`CalendarCollection`] entries.
///
/// Works across Nextcloud, Radicale, Fastmail, Baikal, and Apple iCloud XML
/// namespace prefix conventions (`d:`, `D:`, `cs:`, `cal:`, `C:`, or default `xmlns`).
///
/// # Errors
/// Returns [`CalDavError::XmlParse`] if the payload is not a WebDAV multistatus document.
pub fn parse_calendar_list_multistatus(xml: &str) -> Result<Vec<CalendarCollection>, CalDavError> {
    let responses = extract_multistatus_responses(xml)?;
    let mut calendars = Vec::new();

    for block in responses {
        let Some(href) = find_element_text(block, "href") else {
            continue;
        };
        let is_calendar =
            find_element_inner(block, "resourcetype").is_some_and(|rt| has_element(rt, "calendar"));
        if !is_calendar {
            continue;
        }

        let display_name = find_element_text(block, "displayname").unwrap_or_default();
        let ctag = find_element_text(block, "getctag").filter(|s| !s.is_empty());
        let color = find_element_text(block, "calendar-color").filter(|s| !s.is_empty());

        let (supports_events, supports_todos) =
            match find_element_inner(block, "supported-calendar-component-set") {
                Some(comp_xml) => {
                    let comps = extract_comp_names(comp_xml);
                    if comps.is_empty() {
                        (true, true)
                    } else {
                        (
                            comps.iter().any(|c| c.eq_ignore_ascii_case("VEVENT")),
                            comps.iter().any(|c| c.eq_ignore_ascii_case("VTODO")),
                        )
                    }
                }
                None => (true, true),
            };

        calendars.push(CalendarCollection {
            href: href.trim().to_owned(),
            display_name: display_name.trim().to_owned(),
            ctag,
            supports_events,
            supports_todos,
            color,
        });
    }

    Ok(calendars)
}

/// Parses a WebDAV `PROPFIND` or CalDAV `REPORT` multistatus XML response into
/// [`CalendarObject`] records containing `href`, `etag`, and optional `calendar-data`.
///
/// # Errors
/// Returns [`CalDavError::XmlParse`] if the payload is not a WebDAV multistatus document.
pub fn parse_calendar_objects_multistatus(xml: &str) -> Result<Vec<CalendarObject>, CalDavError> {
    let responses = extract_multistatus_responses(xml)?;
    let mut objects = Vec::new();

    for block in responses {
        let Some(href) = find_element_text(block, "href") else {
            continue;
        };
        let etag = find_element_text(block, "getetag")
            .map(|e| e.trim().to_owned())
            .filter(|e| !e.is_empty());
        let calendar_data =
            find_element_text(block, "calendar-data").filter(|d| !d.trim().is_empty());

        if etag.is_none() && calendar_data.is_none() {
            continue;
        }

        objects.push(CalendarObject {
            href: href.trim().to_owned(),
            etag,
            calendar_data,
        });
    }

    Ok(objects)
}

/// Pure-Rust blocking CalDAV client supporting discovery, delta queries, ETag-guarded
/// `PUT`, and `DELETE`.
pub struct CalDavClient {
    config: CalDavConfig,
    base_url: Url,
    auth_header: String,
    agent: Agent,
}

impl fmt::Debug for CalDavClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CalDavClient")
            .field("config", &self.config)
            .field("base_url", &self.base_url.as_str())
            .finish()
    }
}

impl CalDavClient {
    /// Creates a new [`CalDavClient`] after validating `config.base_url` against
    /// `config.network_policy`.
    ///
    /// # Errors
    /// Returns [`CalDavError::NetworkPolicy`] if `base_url` violates the configured
    /// SSRF or TLS policy.
    pub fn new(config: CalDavConfig) -> Result<Self, CalDavError> {
        let base_url = validate_outbound_url(&config.base_url, config.network_policy)?;
        let raw_creds = format!("{}:{}", config.username, config.password);
        let auth_header = format!("Basic {}", base64_encode(raw_creds.as_bytes()));
        let agent = build_http_agent(config.network_policy);
        Ok(Self {
            config,
            base_url,
            auth_header,
            agent,
        })
    }

    /// Returns the validated base URL of this CalDAV client.
    #[must_use]
    pub fn base_url(&self) -> &str {
        self.base_url.as_str()
    }

    /// Issues a `PROPFIND` (`Depth: 1`) against the base URL to discover calendars
    /// and their current `getctag` values.
    ///
    /// # Errors
    /// Returns [`CalDavError`] on network, authentication, HTTP status, or XML failures.
    pub fn discover_calendars(&self) -> Result<Vec<CalendarCollection>, CalDavError> {
        let body = build_propfind_calendars_xml();
        let (status, _, text) =
            self.send_webdav("PROPFIND", &self.base_url, Some("1"), Some(&body), &[])?;
        if status != 207 && !(200..300).contains(&status) {
            return Err(map_error_status(status, self.base_url.as_str()));
        }
        parse_calendar_list_multistatus(&text)
    }

    /// Issues a lightweight `PROPFIND` (`Depth: 1`) against `calendar_href` to list
    /// current object hrefs and ETags.
    ///
    /// # Errors
    /// Returns [`CalDavError`] on policy, transport, HTTP status, or XML failures.
    pub fn fetch_etags(&self, calendar_href: &str) -> Result<Vec<CalendarObject>, CalDavError> {
        let target = self.resolve_href(calendar_href)?;
        let body = build_propfind_etags_xml();
        let (status, _, text) =
            self.send_webdav("PROPFIND", &target, Some("1"), Some(&body), &[])?;
        if status != 207 && !(200..300).contains(&status) {
            return Err(map_error_status(status, calendar_href));
        }
        parse_calendar_objects_multistatus(&text)
    }

    /// Issues a CalDAV `REPORT` (`calendar-query`, `Depth: 1`) for events overlapping
    /// `[start_utc, end_utc]`.
    ///
    /// # Errors
    /// Returns [`CalDavError`] on policy, transport, HTTP status, or XML failures.
    pub fn sync_time_range(
        &self,
        calendar_href: &str,
        start_utc: AbsoluteInstant,
        end_utc: AbsoluteInstant,
    ) -> Result<Vec<CalendarObject>, CalDavError> {
        let target = self.resolve_href(calendar_href)?;
        let body = build_calendar_query_xml(start_utc, end_utc);
        let (status, _, text) = self.send_webdav("REPORT", &target, Some("1"), Some(&body), &[])?;
        if status != 207 && !(200..300).contains(&status) {
            return Err(map_error_status(status, calendar_href));
        }
        parse_calendar_objects_multistatus(&text)
    }

    /// Uploads an RFC 5545 `.ics` resource with `PUT` and ETag conflict protection.
    ///
    /// Returns the server's updated `ETag` response header, if present.
    ///
    /// # Errors
    /// Returns [`CalDavError::PreconditionFailed`] on HTTP 412 when the remote ETag
    /// changed concurrently, or another [`CalDavError`] on network/auth failure.
    pub fn put_ics(
        &self,
        resource_href: &str,
        ics_body: &str,
        precondition: PutPrecondition,
    ) -> Result<Option<String>, CalDavError> {
        let target = self.resolve_href(resource_href)?;
        let mut extra_headers: Vec<(&str, String)> =
            vec![("Content-Type", "text/calendar; charset=utf-8".to_owned())];
        match precondition {
            PutPrecondition::CreateOnly => {
                extra_headers.push(("If-None-Match", "*".to_owned()));
            }
            PutPrecondition::IfMatch(etag) => {
                extra_headers.push(("If-Match", etag));
            }
            PutPrecondition::Unconditional => {}
        }

        let (status, etag, _) =
            self.send_webdav("PUT", &target, None, Some(ics_body), &extra_headers)?;
        if !(200..300).contains(&status) {
            return Err(map_error_status(status, resource_href));
        }
        Ok(etag)
    }

    /// Deletes a CalDAV resource with optional ETag conflict protection (`If-Match`).
    ///
    /// # Errors
    /// Returns [`CalDavError::PreconditionFailed`] on HTTP 412 or another [`CalDavError`]
    /// on network/auth failure.
    pub fn delete_resource(
        &self,
        resource_href: &str,
        precondition: DeletePrecondition,
    ) -> Result<(), CalDavError> {
        let target = self.resolve_href(resource_href)?;
        let mut extra_headers: Vec<(&str, String)> = Vec::new();
        if let DeletePrecondition::IfMatch(etag) = precondition {
            extra_headers.push(("If-Match", etag));
        }

        let (status, _, _) = self.send_webdav("DELETE", &target, None, None, &extra_headers)?;
        if !(200..300).contains(&status) {
            return Err(map_error_status(status, resource_href));
        }
        Ok(())
    }

    fn resolve_href(&self, href: &str) -> Result<Url, CalDavError> {
        let joined = self
            .base_url
            .join(href)
            .map_err(|err| CalDavError::Request(format!("invalid href '{href}': {err}")))?;
        validate_outbound_url(joined.as_str(), self.config.network_policy)?;
        Ok(joined)
    }

    fn send_webdav(
        &self,
        method_name: &str,
        url: &Url,
        depth: Option<&str>,
        body: Option<&str>,
        extra_headers: &[(&str, String)],
    ) -> Result<(u16, Option<String>, String), CalDavError> {
        verify_resolved_ips(url, self.config.network_policy)?;

        let method = ureq::http::Method::from_bytes(method_name.as_bytes())
            .map_err(|err| CalDavError::Request(err.to_string()))?;

        let mut builder = ureq::http::Request::builder()
            .method(method)
            .uri(url.as_str())
            .header("Authorization", &self.auth_header);

        if let Some(d) = depth {
            builder = builder.header("Depth", d);
        }

        let has_content_type = extra_headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("Content-Type"));
        if body.is_some() && !has_content_type {
            builder = builder.header("Content-Type", "application/xml; charset=utf-8");
        }

        for (key, value) in extra_headers {
            builder = builder.header(*key, value.as_str());
        }

        let mut response = match body {
            Some(payload) => {
                let req = builder
                    .body(payload.to_owned())
                    .map_err(|err| CalDavError::Request(err.to_string()))?;
                self.agent
                    .run(req)
                    .map_err(|err| CalDavError::Transport(err.to_string()))?
            }
            None => {
                let req = builder
                    .body(())
                    .map_err(|err| CalDavError::Request(err.to_string()))?;
                self.agent
                    .run(req)
                    .map_err(|err| CalDavError::Transport(err.to_string()))?
            }
        };

        let status = response.status().as_u16();
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

        let text =
            read_bounded_utf8(response.body_mut(), MAX_RESPONSE_BYTES).map_err(
                |err| match err {
                    crate::ics::IcsError::ResponseTooLarge { limit } => {
                        CalDavError::ResponseTooLarge { limit }
                    }
                    other => CalDavError::Transport(other.to_string()),
                },
            )?;

        Ok((status, etag, text))
    }
}

fn map_error_status(status: u16, href: &str) -> CalDavError {
    match status {
        401 | 403 => CalDavError::Unauthorized { status },
        412 => CalDavError::PreconditionFailed {
            href: href.to_owned(),
        },
        other => CalDavError::HttpStatus { status: other },
    }
}

fn format_caldav_utc(instant: AbsoluteInstant) -> String {
    let l = utc_instant_to_floating(instant);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        l.year, l.month, l.day, l.hour, l.minute, l.second
    )
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn unescape_xml(input: &str) -> String {
    let trimmed = input.trim();
    if let Some(cdata) = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
    {
        return cdata.to_owned();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after.find(';') {
            let entity = &after[..semi_idx];
            if let Some(decoded) = decode_xml_entity(entity) {
                out.push_str(&decoded);
                rest = &after[semi_idx + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_xml_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_owned()),
        "lt" => Some("<".to_owned()),
        "gt" => Some(">".to_owned()),
        "quot" => Some("\"".to_owned()),
        "apos" => Some("'".to_owned()),
        other => {
            if let Some(hex) = other
                .strip_prefix("#x")
                .or_else(|| other.strip_prefix("#X"))
            {
                let code = u32::from_str_radix(hex, 16).ok()?;
                return char::from_u32(code).map(|c| c.to_string());
            }
            if let Some(dec) = other.strip_prefix('#') {
                let code = dec.parse::<u32>().ok()?;
                return char::from_u32(code).map(|c| c.to_string());
            }
            None
        }
    }
}

fn extract_multistatus_responses(xml: &str) -> Result<Vec<&str>, CalDavError> {
    if !has_element(xml, "multistatus") {
        return Err(CalDavError::XmlParse(
            "expected WebDAV <multistatus> root element".to_owned(),
        ));
    }
    Ok(find_all_element_inners(xml, "response"))
}

fn has_element(xml: &str, local_name: &str) -> bool {
    find_next_tag(xml, local_name, 0).is_some()
}

fn find_element_text(xml: &str, local_name: &str) -> Option<String> {
    find_element_inner(xml, local_name).map(unescape_xml)
}

fn find_element_inner<'a>(xml: &'a str, local_name: &str) -> Option<&'a str> {
    find_all_element_inners(xml, local_name).into_iter().next()
}

fn find_all_element_inners<'a>(xml: &'a str, local_name: &str) -> Vec<&'a str> {
    let mut results = Vec::new();
    let mut cursor = 0_usize;
    while let Some(open) = find_next_tag(xml, local_name, cursor) {
        if open.self_closing {
            cursor = open.tag_end;
            continue;
        }
        if let Some(close) = find_matching_close(xml, local_name, open.tag_end) {
            results.push(&xml[open.tag_end..close.start]);
            cursor = close.end;
        } else {
            break;
        }
    }
    results
}

fn extract_comp_names(comp_xml: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut cursor = 0_usize;
    while let Some(open) = find_next_tag(comp_xml, "comp", cursor) {
        let tag_slice = &comp_xml[open.tag_start..open.tag_end];
        if let Some(val) = extract_xml_attr(tag_slice, "name") {
            names.push(val);
        }
        cursor = open.tag_end;
    }
    names
}

fn extract_xml_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower_tag = tag.to_ascii_lowercase();
    let pattern = format!("{}=", attr_name.to_ascii_lowercase());
    let idx = lower_tag.find(&pattern)?;
    let after = &tag[idx + pattern.len()..];
    let quote = after.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let rest = &after[1..];
    let end = rest.find(quote)?;
    Some(rest[..end].to_owned())
}

struct TagMatch {
    tag_start: usize,
    tag_end: usize,
    self_closing: bool,
}

struct CloseMatch {
    start: usize,
    end: usize,
}

fn find_next_tag(xml: &str, target_local: &str, from: usize) -> Option<TagMatch> {
    let bytes = xml.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        let rel = xml[i..].find('<')?;
        let start = i + rel;
        // Skip comments, processing instructions, CDATA, and closing tags.
        if xml[start..].starts_with("<!--") {
            let end = xml[start + 4..].find("-->")?;
            i = start + 4 + end + 3;
            continue;
        }
        if xml[start..].starts_with("<![CDATA[") {
            let end = xml[start + 9..].find("]]>")?;
            i = start + 9 + end + 3;
            continue;
        }
        if xml[start..].starts_with("<?") {
            let end = xml[start + 2..].find("?>")?;
            i = start + 2 + end + 2;
            continue;
        }
        if xml[start..].starts_with("</") {
            let end = xml[start + 2..].find('>')?;
            i = start + 2 + end + 1;
            continue;
        }

        let end_rel = find_tag_close_gt(&xml[start + 1..])?;
        let tag_end = start + 1 + end_rel + 1;
        let inside = xml[start + 1..tag_end - 1].trim();
        let self_closing = inside.ends_with('/');
        let header = inside.trim_end_matches('/').trim();
        let raw_name = header.split_whitespace().next().unwrap_or("");
        if strip_xml_prefix(raw_name).eq_ignore_ascii_case(target_local) {
            return Some(TagMatch {
                tag_start: start,
                tag_end,
                self_closing,
            });
        }
        i = tag_end;
    }
    None
}

fn find_matching_close(xml: &str, target_local: &str, from: usize) -> Option<CloseMatch> {
    let bytes = xml.as_bytes();
    let mut depth = 1_usize;
    let mut i = from;
    while i < bytes.len() {
        let rel = xml[i..].find('<')?;
        let start = i + rel;
        if xml[start..].starts_with("<!--") {
            let end = xml[start + 4..].find("-->")?;
            i = start + 4 + end + 3;
            continue;
        }
        if xml[start..].starts_with("<![CDATA[") {
            let end = xml[start + 9..].find("]]>")?;
            i = start + 9 + end + 3;
            continue;
        }
        if xml[start..].starts_with("<?") {
            let end = xml[start + 2..].find("?>")?;
            i = start + 2 + end + 2;
            continue;
        }

        if let Some(after_slash) = xml[start..].strip_prefix("</") {
            let end_rel = after_slash.find('>')?;
            let raw_name = after_slash[..end_rel].trim();
            let close_end = start + 2 + end_rel + 1;
            if strip_xml_prefix(raw_name).eq_ignore_ascii_case(target_local) {
                depth -= 1;
                if depth == 0 {
                    return Some(CloseMatch {
                        start,
                        end: close_end,
                    });
                }
            }
            i = close_end;
        } else {
            let end_rel = find_tag_close_gt(&xml[start + 1..])?;
            let tag_end = start + 1 + end_rel + 1;
            let inside = xml[start + 1..tag_end - 1].trim();
            let self_closing = inside.ends_with('/');
            let header = inside.trim_end_matches('/').trim();
            let raw_name = header.split_whitespace().next().unwrap_or("");
            if !self_closing && strip_xml_prefix(raw_name).eq_ignore_ascii_case(target_local) {
                depth += 1;
            }
            i = tag_end;
        }
    }
    None
}

fn find_tag_close_gt(slice: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (idx, ch) in slice.char_indices() {
        match (quote, ch) {
            (None, '"' | '\'') => quote = Some(ch),
            (Some(q), c) if q == c => quote = None,
            (None, '>') => return Some(idx),
            _ => {}
        }
    }
    None
}

fn strip_xml_prefix(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

/// Pure-Rust RFC 4648 standard Base64 encoder used for CalDAV Basic Authentication.
fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(char::from(TABLE[((triple >> 18) & 0x3f) as usize]));
        out.push(char::from(TABLE[((triple >> 12) & 0x3f) as usize]));
        if chunk.len() > 1 {
            out.push(char::from(TABLE[((triple >> 6) & 0x3f) as usize]));
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(char::from(TABLE[(triple & 0x3f) as usize]));
        } else {
            out.push('=');
        }
    }
    out
}
