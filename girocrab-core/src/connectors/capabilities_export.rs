//! Privacy-safe bank capability report for GitHub issues.
//!
//! Exports public protocol metadata for a bank connection (FinTS BPD segments,
//! TAN method codes/names, pain/camt formats, or non-FinTS connector metadata)
//! plus a suggested `BANK_MATRIX` snippet. Never includes personal data
//! (IBANs, account numbers, login names, PINs, balances, TAN medium / device
//! names, or customer/system IDs) and runs the rendered output through
//! [`crate::report_sanitizer::sanitize_report_text`] as defense-in-depth.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use crate::connectors::catalog::{BANK_MATRIX, Capability, Interface, Status, descriptor};
use crate::connectors::fints::IMPLEMENTED_SEGMENTS;
use crate::connectors::fints_directory;
use crate::error::{CoreError, CoreResult};
use crate::i18n::trf;
use crate::models::ConnectorKind;
use crate::report_sanitizer::sanitize_report_text;
use crate::secret::SecretJson;
use crate::vault::enable_banking_apps::{APP_ID_KEY, PEM_KEY, own_keys};

/// Maximum number of FinTS segments listed on one Markdown line so lines stay
/// well below `sync_log::scrub`'s 2,000-character cap even with 120+ segments.
const SEGMENTS_PER_LINE: usize = 8;

/// Slot placeholders inserted ONLY on their own verified metadata lines (never
/// via global `.replace` on untrusted text) and substituted back after
/// `report_sanitizer` runs.
const SLOT_BLZ: &str = "__GC_SLOT_BLZ__";
const SLOT_URL: &str = "__GC_SLOT_URL__";
const SLOT_BPD_VER: &str = "__GC_SLOT_BPD_VER__";

/// Subset of `FinTsState` relevant for capability reporting.
/// Sensitive fields (`tan_medium`, `system_id`) are extracted solely to feed
/// the sanitizer's redaction list and are never rendered.
#[derive(Debug, Default)]
struct FinTsBpdView {
    bpd_version: String,
    versions: BTreeMap<String, Vec<u32>>,
    pain_formats: BTreeMap<String, Vec<String>>,
    camt_formats: Vec<String>,
    hkeka_formats: BTreeMap<u32, Vec<String>>,
    tan_functions: Vec<(String, String)>,
    tan_methods: BTreeMap<String, String>,
    tan_function_versions: BTreeMap<String, u32>,
    tan_required: BTreeMap<String, bool>,
    sec_func: String,
    tan_method_name: String,
    vop_orders: Vec<String>,
    kaz_storage_days: i64,
    caz_storage_days: i64,
    kku_storage_days: i64,
    single_step: bool,
    is_demo: bool,
    // Defense-in-depth redaction only — never rendered:
    tan_medium: String,
    system_id: String,
}

impl FinTsBpdView {
    /// Parses each field independently from `&Value` without cloning the
    /// `SecretJson` tree, so a `null` or drifted field never wipes the rest of
    /// the BPD or skips extracting `tan_medium`/`system_id` for redaction.
    fn from_value(v: &Value) -> Self {
        let Some(obj) = v.as_object() else {
            return Self::default();
        };
        let get_str = |key: &str| -> String {
            obj.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let get_i64 =
            |key: &str| -> i64 { obj.get(key).and_then(Value::as_i64).unwrap_or_default() };
        let get_bool =
            |key: &str| -> bool { obj.get(key).and_then(Value::as_bool).unwrap_or_default() };
        let get_str_vec = |key: &str| -> Vec<String> {
            obj.get(key)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };

        let mut versions = BTreeMap::new();
        if let Some(map) = obj.get("versions").and_then(Value::as_object) {
            for (seg, val) in map {
                if let Some(arr) = val.as_array() {
                    let vs: Vec<u32> = arr
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|n| u32::try_from(n).ok())
                        .collect();
                    if !vs.is_empty() {
                        versions.insert(seg.clone(), vs);
                    }
                }
            }
        }

        let mut pain_formats = BTreeMap::new();
        let pain_val = obj.get("pain_formats").or_else(|| obj.get("pain_versions"));
        if let Some(map) = pain_val.and_then(Value::as_object) {
            for (seg, val) in map {
                if let Some(arr) = val.as_array() {
                    let fmts: Vec<String> = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                    if !fmts.is_empty() {
                        pain_formats.insert(seg.clone(), fmts);
                    }
                }
            }
        }

        let mut hkeka_formats = BTreeMap::new();
        if let Some(map) = obj.get("hkeka_formats").and_then(Value::as_object) {
            for (ver_str, val) in map {
                if let Ok(ver) = ver_str.parse::<u32>()
                    && let Some(arr) = val.as_array()
                {
                    let fmts: Vec<String> = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect();
                    hkeka_formats.insert(ver, fmts);
                }
            }
        }

        let mut tan_functions = Vec::new();
        if let Some(arr) = obj.get("tan_functions").and_then(Value::as_array) {
            for item in arr {
                if let Some(pair) = item.as_array()
                    && pair.len() >= 2
                    && let (Some(code), Some(name)) = (pair[0].as_str(), pair[1].as_str())
                {
                    tan_functions.push((code.to_string(), name.to_string()));
                }
            }
        }

        let mut tan_methods = BTreeMap::new();
        if let Some(map) = obj.get("tan_methods").and_then(Value::as_object) {
            for (code, val) in map {
                let dk = val
                    .as_object()
                    .and_then(|o| o.get("dk_method"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                tan_methods.insert(code.clone(), dk);
            }
        }

        let mut tan_function_versions = BTreeMap::new();
        if let Some(map) = obj.get("tan_function_versions").and_then(Value::as_object) {
            for (code, val) in map {
                if let Some(v) = val.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    tan_function_versions.insert(code.clone(), v);
                }
            }
        }

        let mut tan_required = BTreeMap::new();
        if let Some(map) = obj.get("tan_required").and_then(Value::as_object) {
            for (seg, val) in map {
                if let Some(req) = val.as_bool() {
                    tan_required.insert(seg.clone(), req);
                }
            }
        }

        Self {
            bpd_version: get_str("bpd_version"),
            versions,
            pain_formats,
            camt_formats: get_str_vec("camt_formats"),
            hkeka_formats,
            tan_functions,
            tan_methods,
            tan_function_versions,
            tan_required,
            sec_func: get_str("sec_func"),
            tan_method_name: get_str("tan_method_name"),
            vop_orders: get_str_vec("vop_orders"),
            kaz_storage_days: get_i64("kaz_storage_days"),
            caz_storage_days: get_i64("caz_storage_days"),
            kku_storage_days: get_i64("kku_storage_days"),
            single_step: get_bool("single_step"),
            is_demo: get_bool("demo"),
            tan_medium: get_str("tan_medium"),
            system_id: get_str("system_id"),
        }
    }
}

/// Builds a privacy-safe Markdown capability report for `connection_id`.
pub(crate) fn export_connection_capabilities(
    db: &Connection,
    connection_id: i64,
) -> CoreResult<String> {
    let (connector_key, display_name, bank_code, login_name, state_json): (
        String,
        String,
        String,
        String,
        SecretJson,
    ) = db
        .query_row(
            "SELECT connector, display_name, bank_code, login_name, state_json
               FROM bank_connections
              WHERE id = ?1 AND deleted_ms IS NULL",
            [connection_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(|| CoreError::NotFound {
            what: trf("Bankzugang {0}", &[&connection_id]),
        })?;

    let kind = ConnectorKind::from_str(&connector_key)
        .ok_or_else(|| CoreError::invalid(&connector_key))?;

    let mut known_terms =
        collect_connection_personal_terms(db, connection_id, &login_name, &display_name)?;

    let is_fints = matches!(
        kind,
        ConnectorKind::VolksbankKasselGoettingen
            | ConnectorKind::Direkt1822
            | ConnectorKind::FinTsGeneric
    );

    let (raw, bank_name, slots) = if is_fints {
        let bpd = state_json.with_value(|v| CoreResult::Ok(FinTsBpdView::from_value(v)))?;
        add_term(&mut known_terms, &bpd.tan_medium);
        add_term(&mut known_terms, &bpd.system_id);
        render_fints_report(db, kind, &connector_key, &bank_code, &bpd, &known_terms)?
    } else {
        render_non_fints_report(db, connection_id, kind, &connector_key, &known_terms)?
    };

    // Never let a personal term that happens to equal the public bank name redact the bank name.
    let bank_lower = bank_name.to_lowercase();
    known_terms.retain(|t| t.to_lowercase() != bank_lower);

    Ok(sanitize_report_lines(&raw, &known_terms, &slots))
}

fn render_fints_report(
    db: &Connection,
    kind: ConnectorKind,
    connector_key: &str,
    bank_code: &str,
    bpd: &FinTsBpdView,
    known_terms: &[String],
) -> CoreResult<(String, String, Vec<(&'static str, String)>)> {
    let blz = ConnectorKind::fints_blz(connector_key)
        .map(str::to_string)
        .or_else(|| {
            let trimmed = bank_code.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })
        .unwrap_or_else(|| descriptor(kind).bank_code);
    let blz_is_valid = blz.len() == 8 && blz.bytes().all(|b| b.is_ascii_digit());

    let dir_entry = fints_directory::lookup(&blz);
    let bank_name = clean_inline(
        &dir_entry
            .as_ref()
            .map(|e| e.name.clone())
            .unwrap_or_else(|| descriptor(kind).name),
    );

    let stored_url = get_setting(db, &format!("fints.url.{blz}"))?
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());
    let dir_url = dir_entry.as_ref().map(|e| e.url.trim().to_string());
    fn normalized(u: &str) -> &str {
        u.trim().trim_end_matches('/')
    }
    let matched_directory_url = match (&stored_url, &dir_url) {
        (Some(stored), Some(dir)) if normalized(stored) == normalized(dir) => Some(dir.clone()),
        (None, Some(dir)) => Some(dir.clone()),
        _ => None,
    };

    let is_rah10 = connector_key.ends_with(":rah10");
    let protocol = if is_rah10 {
        "FinTS 3.0 RAH-10 (keyfile)"
    } else {
        "FinTS 3.0 PIN/TAN"
    };

    let mut slots: Vec<(&'static str, String)> = Vec::new();

    let mut out = String::new();
    if bpd.is_demo {
        let _ = writeln!(out, "### Bank Capabilities Report (FinTS · Demo)");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "> **Demo data:** Fictional BPD fixture from `--demo-seed` (not from a live bank sync)."
        );
    } else {
        let _ = writeln!(out, "### Bank Capabilities Report (FinTS)");
    }
    let _ = writeln!(out);
    let _ = writeln!(out, "- **Exported:** `{}`", crate::dates::today_iso());
    let _ = writeln!(out, "- **GiroCrab:** `v{}`", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "- **Bank:** {bank_name}");
    if blz_is_valid {
        slots.push((SLOT_BLZ, blz.clone()));
        let _ = writeln!(out, "- **BLZ:** `{SLOT_BLZ}`");
    } else if !blz.is_empty() {
        let _ = writeln!(out, "- **BLZ:** `{}`", clean_inline(&blz));
    }
    let _ = writeln!(out, "- **Interface:** {protocol}");
    if !is_rah10 {
        if let Some(dir) = matched_directory_url {
            slots.push((SLOT_URL, dir));
            let _ = writeln!(out, "- **FinTS URL:** `{SLOT_URL}`");
        } else if stored_url.is_some() {
            let _ = writeln!(out, "- **FinTS URL:** (custom URL)");
        }
    }

    let has_bpd =
        !bpd.versions.is_empty() || !bpd.bpd_version.is_empty() || !bpd.tan_functions.is_empty();

    if !has_bpd {
        let _ = writeln!(out, "- **BPD:** not cached yet");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "> No cached BPD (Bankparameterdaten) found for this connection yet. Please run one sync first so GiroCrab caches the bank's BPD, then copy the bank capabilities again."
        );
        return Ok((out, bank_name, slots));
    }

    let bpd_ver = clean_inline(&bpd.bpd_version);
    if bpd_ver.is_empty() {
        let _ = writeln!(out, "- **BPD version:** `unknown`");
    } else if bpd_ver.bytes().all(|b| b.is_ascii_digit())
        && !known_terms.iter().any(|t| t == &bpd_ver)
    {
        slots.push((SLOT_BPD_VER, bpd_ver));
        let _ = writeln!(out, "- **BPD version:** `{SLOT_BPD_VER}`");
    } else {
        let _ = writeln!(out, "- **BPD version:** `{bpd_ver}`");
    }

    // History window (storage days from HIKAZS / HICAZS / HIKKUS)
    let mut storage_parts = Vec::new();
    if bpd.kaz_storage_days > 0 {
        storage_parts.push(format!("`HKKAZ`: {} d", bpd.kaz_storage_days));
    }
    if bpd.caz_storage_days > 0 {
        storage_parts.push(format!("`HKCAZ`: {} d", bpd.caz_storage_days));
    }
    if bpd.kku_storage_days > 0 {
        storage_parts.push(format!("`HKKKU`: {} d", bpd.kku_storage_days));
    }
    if !storage_parts.is_empty() {
        let _ = writeln!(
            out,
            "- **History window (BPD):** {}",
            storage_parts.join(", ")
        );
    }

    let caps = map_fints_capabilities(bpd);
    let _ = writeln!(out);
    let _ = writeln!(out, "#### Mapped `BANK_MATRIX` Capabilities");
    if caps.is_empty() {
        let _ = writeln!(out, "- *(none detected from BPD)*");
    } else {
        for cap in &caps {
            let _ = writeln!(out, "- `{cap:?}`");
        }
    }

    // Transfer & payment breakdown
    let transfer_details = collect_transfer_details(bpd);
    if !transfer_details.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### Payment & Transfer Segments");
        for detail in transfer_details {
            let _ = writeln!(out, "- {detail}");
        }
    }

    // TAN methods (code + bank method name only; never user-specific TAN medium / device name)
    let tan_lines = collect_tan_method_lines(bpd);
    if !tan_lines.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### TAN Methods (BPD / 3920)");
        for line in tan_lines {
            let _ = writeln!(out, "- {line}");
        }
    }

    // HIPINS TAN-required flags
    let tan_req_segs: Vec<String> = bpd
        .tan_required
        .iter()
        .filter(|(_, req)| **req)
        .map(|(seg, _)| format!("`{}`", clean_inline(seg)))
        .collect();
    if !tan_req_segs.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### TAN Required (HIPINS)");
        for chunk in tan_req_segs.chunks(SEGMENTS_PER_LINE) {
            let _ = writeln!(out, "- {}", chunk.join(", "));
        }
    }

    // pain / camt / HKEKA formats
    if !bpd.pain_formats.is_empty() || !bpd.camt_formats.is_empty() || !bpd.hkeka_formats.is_empty()
    {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### Supported Formats");
        for (seg, formats) in &bpd.pain_formats {
            if !formats.is_empty() {
                let _ = writeln!(
                    out,
                    "- **`{}` pain:** {}",
                    clean_inline(seg),
                    format_code_list(formats)
                );
            }
        }
        if !bpd.camt_formats.is_empty() {
            let _ = writeln!(
                out,
                "- **`HKCAZ` camt:** {}",
                format_code_list(&bpd.camt_formats)
            );
        }
        for (ver, formats) in &bpd.hkeka_formats {
            if !formats.is_empty() {
                let _ = writeln!(out, "- **`HKEKA` v{ver}:** {}", format_code_list(formats));
            }
        }
    }

    // Raw BPD segment versions (chunked so 100+ segments never hit scrub's line length cap)
    if !bpd.versions.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### BPD Segments");
        let seg_list: Vec<String> = bpd
            .versions
            .iter()
            .filter(|(_, vs)| !vs.is_empty())
            .map(|(seg, vs)| {
                let mut sorted = vs.clone();
                sorted.sort_unstable();
                sorted.dedup();
                let v_str: Vec<String> = sorted.iter().map(|v| format!("v{v}")).collect();
                format!("`{}` ({})", clean_inline(seg), v_str.join(", "))
            })
            .collect();
        for chunk in seg_list.chunks(SEGMENTS_PER_LINE) {
            let _ = writeln!(out, "- {}", chunk.join(", "));
        }
    }

    // Suggested MatrixEntry snippet (only when capabilities are non-empty)
    if !caps.is_empty() {
        let matrix_kind = match kind {
            ConnectorKind::FinTsGeneric => None,
            other => Some(other),
        };
        let _ = writeln!(out);
        let _ = writeln!(out, "#### Suggested `BANK_MATRIX` Entry");
        let _ = writeln!(out, "```rust");
        append_matrix_entry_snippet(
            &mut out,
            &bank_name,
            matrix_kind,
            Interface::Fints,
            Some(true),
            &caps,
            Status::TestingWanted,
            &[],
            known_terms,
        );
        let _ = writeln!(out, "```");
    }

    Ok((out, bank_name, slots))
}

/// Mirrors `PortalUI.cardUsesEnableBanking`: Amex and Amazon Visa default to
/// the Web-Portal flow unless explicitly switched to Enable Banking AND an
/// Enable Banking application ID + private key are configured.
fn card_uses_enable_banking(
    db: &Connection,
    connection_id: i64,
    kind: ConnectorKind,
) -> CoreResult<bool> {
    let opt_in_key = match kind {
        ConnectorKind::AmericanExpress => "enablebanking.use.amex",
        ConnectorKind::AmazonVisa => "enablebanking.use.amazonvisa",
        _ => return Ok(false),
    };
    if get_setting(db, opt_in_key)?.as_deref().map(str::trim) != Some("1") {
        return Ok(false);
    }
    let [own_id, own_pem] = own_keys(connection_id);
    let has_own = get_setting(db, &own_id)?.is_some_and(|v| !v.trim().is_empty())
        && get_setting(db, &own_pem)?.is_some_and(|v| !v.trim().is_empty());
    let has_global = get_setting(db, APP_ID_KEY)?.is_some_and(|v| !v.trim().is_empty())
        && get_setting(db, PEM_KEY)?.is_some_and(|v| !v.trim().is_empty());
    Ok(has_own || has_global)
}

fn render_non_fints_report(
    db: &Connection,
    connection_id: i64,
    kind: ConnectorKind,
    connector_key: &str,
    known_terms: &[String],
) -> CoreResult<(String, String, Vec<(&'static str, String)>)> {
    let desc = descriptor(kind);

    let is_hybrid_card = matches!(
        kind,
        ConnectorKind::AmericanExpress | ConnectorKind::AmazonVisa
    );
    let hybrid_uses_eb = is_hybrid_card && card_uses_enable_banking(db, connection_id, kind)?;

    let (eb_country, eb_aspsp) = match kind {
        ConnectorKind::EnableBanking => match ConnectorKind::enable_banking_target(connector_key) {
            Some((cc, aspsp)) => (Some(cc.to_string()), Some(aspsp.to_string())),
            None => (None, None),
        },
        ConnectorKind::AmericanExpress if hybrid_uses_eb => (
            get_setting(db, "enablebanking.country.amex")?
                .filter(|v| !v.trim().is_empty())
                .or_else(|| Some("DE".to_string())),
            get_setting(db, "enablebanking.aspsp.amex")?
                .filter(|v| !v.trim().is_empty())
                .or_else(|| Some("American Express".to_string())),
        ),
        ConnectorKind::AmazonVisa if hybrid_uses_eb => (
            get_setting(db, "enablebanking.country.amazonvisa")?
                .filter(|v| !v.trim().is_empty())
                .or_else(|| Some("DE".to_string())),
            get_setting(db, "enablebanking.aspsp.amazonvisa")?
                .filter(|v| !v.trim().is_empty())
                .or_else(|| Some("Open Bank".to_string())),
        ),
        _ => (None, None),
    };

    // Resolve the matching BANK_MATRIX row:
    // - Hybrid cards in default Web-Portal mode match their "(Web-Portal)" row.
    // - Generic Enable Banking ASPSPs match an existing `kind: None` EnableBanking row if present.
    let matrix_entry = if is_hybrid_card && !hybrid_uses_eb {
        let portal_name = match kind {
            ConnectorKind::AmericanExpress => "American Express (Web-Portal)",
            ConnectorKind::AmazonVisa => "Amazon Visa (Web-Portal)",
            _ => "",
        };
        BANK_MATRIX
            .iter()
            .find(|e| e.name == portal_name && e.interface == Interface::WebPortal)
    } else if kind == ConnectorKind::EnableBanking
        && let Some(ref aspsp) = eb_aspsp
    {
        let aspsp_lower = aspsp.trim().to_lowercase();
        BANK_MATRIX
            .iter()
            .find(|e| {
                e.kind.is_none()
                    && e.interface == Interface::EnableBanking
                    && e.name.to_lowercase() == aspsp_lower
            })
            .or_else(|| BANK_MATRIX.iter().find(|e| e.kind == Some(kind)))
    } else {
        BANK_MATRIX.iter().find(|e| e.kind == Some(kind))
    };

    let matched_specific_eb = kind == ConnectorKind::EnableBanking
        && eb_aspsp.is_some()
        && matrix_entry.is_some_and(|e| e.kind.is_none());

    let bank_name = clean_inline(&if kind == ConnectorKind::EnableBanking {
        eb_aspsp
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| desc.name.clone())
    } else {
        matrix_entry
            .map(|e| e.name.to_string())
            .unwrap_or_else(|| desc.name.clone())
    });

    let interface = matrix_entry
        .map(|e| e.interface)
        .unwrap_or(Interface::DirectPortal);
    let official = matrix_entry.and_then(|e| e.official);
    let capabilities = matrix_entry.map(|e| e.capabilities).unwrap_or(&[]);
    let documented_status = matrix_entry
        .map(|e| e.status)
        .unwrap_or(Status::TestingWanted);
    let snippet_status =
        if kind == ConnectorKind::EnableBanking && eb_aspsp.is_some() && !matched_specific_eb {
            Status::TestingWanted
        } else {
            documented_status
        };
    let issues = matrix_entry.map(|e| e.issues).unwrap_or(&[]);

    let mut out = String::new();
    let _ = writeln!(out, "### Bank Capabilities Report");
    let _ = writeln!(out);
    let _ = writeln!(out, "- **Exported:** `{}`", crate::dates::today_iso());
    let _ = writeln!(out, "- **GiroCrab:** `v{}`", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "- **Bank / Connector:** {bank_name}");
    let _ = writeln!(
        out,
        "- **Connector kind:** `{}` (`ConnectorKind::{kind:?}`)",
        kind.as_str()
    );
    let _ = writeln!(out, "- **Interface:** `Interface::{interface:?}`");
    if let Some(is_official) = official {
        let _ = writeln!(out, "- **Official interface:** `{is_official}`");
    }
    if let Some(ref aspsp) = eb_aspsp {
        let _ = writeln!(out, "- **Enable Banking ASPSP:** `{}`", clean_inline(aspsp));
    }
    if let Some(ref cc) = eb_country {
        let _ = writeln!(out, "- **Country:** `{}`", clean_inline(cc));
    }
    let _ = writeln!(
        out,
        "- **Documented status:** `Status::{documented_status:?}`"
    );
    if !issues.is_empty() {
        let issue_refs: Vec<String> = issues.iter().map(|n| format!("#{n}")).collect();
        let _ = writeln!(out, "- **Tracking issues:** {}", issue_refs.join(", "));
    }

    let _ = writeln!(out);
    let _ = writeln!(out, "#### Documented `BANK_MATRIX` Capabilities");
    if capabilities.is_empty() {
        let _ = writeln!(out, "- *(none documented)*");
    } else {
        for cap in capabilities {
            let _ = writeln!(out, "- `{cap:?}`");
        }
    }

    let matrix_kind = if (kind == ConnectorKind::EnableBanking && eb_aspsp.is_some())
        || (is_hybrid_card && !hybrid_uses_eb)
    {
        None
    } else {
        Some(kind)
    };
    if !capabilities.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "#### Suggested `BANK_MATRIX` Entry");
        let _ = writeln!(out, "```rust");
        append_matrix_entry_snippet(
            &mut out,
            &bank_name,
            matrix_kind,
            interface,
            official,
            capabilities,
            snippet_status,
            issues,
            known_terms,
        );
        let _ = writeln!(out, "```");
    }

    Ok((out, bank_name, Vec::new()))
}

/// Highest version of `seg` supported by both the bank's BPD and GiroCrab's
/// `fints::bpd::IMPLEMENTED` table.
fn supported_implemented_version(bpd: &FinTsBpdView, seg: &str) -> Option<u32> {
    let bank_versions = bpd.versions.get(seg)?;
    let client_versions = IMPLEMENTED_SEGMENTS
        .iter()
        .find(|(s, _)| *s == seg)
        .map(|(_, vs)| *vs)?;
    bank_versions
        .iter()
        .copied()
        .filter(|v| client_versions.contains(v))
        .max()
}

/// Whether `HKEKA` in the negotiated version offers PDF (format `"3"`), matching
/// `FinTsConnector::hkeka_offers_pdf` (`fints/statements.rs`). Without HIEKAS
/// format parameters it counts as offered.
fn hkeka_offers_pdf(bpd: &FinTsBpdView, hkeka_version: u32) -> bool {
    bpd.hkeka_formats
        .get(&hkeka_version)
        .is_none_or(|formats| formats.iter().any(|f| f == "3"))
}

/// Maps FinTS BPD segment codes (intersected with `fints::bpd::IMPLEMENTED`)
/// to `BANK_MATRIX` capabilities in canonical order.
fn map_fints_capabilities(bpd: &FinTsBpdView) -> Vec<Capability> {
    let has = |seg: &str| supported_implemented_version(bpd, seg).is_some();
    let mut caps = Vec::new();
    if has("HKKAZ") || has("HKCAZ") || has("HKKKU") || has("DKKKU") {
        caps.push(Capability::Transactions);
    }
    if has("HKSAL") || has("HKKKU") || has("DKKKU") {
        caps.push(Capability::Balances);
    }
    if has("HKWPD") {
        caps.push(Capability::Securities);
    }
    if has("HKCCS") || has("HKIPZ") || has("HKCSE") || has("HKCCM") || has("HKCUM") {
        caps.push(Capability::Transfers);
    }
    if has("HKCDB") || has("HKCDE") || has("HKCDN") || has("HKCDL") {
        caps.push(Capability::StandingOrders);
    }
    let has_docs = has("HKEKP")
        || (has("HKPOF") && has("HKKAA"))
        || supported_implemented_version(bpd, "HKEKA").is_some_and(|v| hkeka_offers_pdf(bpd, v));
    if has_docs {
        caps.push(Capability::Documents);
    }
    caps
}

fn collect_transfer_details(bpd: &FinTsBpdView) -> Vec<String> {
    let has = |seg: &str| supported_implemented_version(bpd, seg).is_some();
    let mut out = Vec::new();
    for (seg, label) in [
        ("HKCCS", "SEPA credit transfer (`HKCCS`)"),
        ("HKIPZ", "SEPA Instant (`HKIPZ`)"),
        ("HKCCM", "SEPA batch transfer (`HKCCM`)"),
        ("HKCUM", "SEPA internal transfer (`HKCUM`)"),
        ("HKCSE", "SEPA scheduled transfer (`HKCSE`)"),
    ] {
        if has(seg) {
            out.push(label.to_string());
        }
    }
    let debit_segs: Vec<&str> = ["HKDSE", "HKDME", "HKDSC", "HKDMC", "HKBSE", "HKBME"]
        .into_iter()
        .filter(|s| has(s))
        .collect();
    if !debit_segs.is_empty() {
        let formatted: Vec<String> = debit_segs.iter().map(|s| format!("`{s}`")).collect();
        out.push(format!("SEPA direct debits ({})", formatted.join(", ")));
    }
    let standing_segs: Vec<&str> = ["HKCDB", "HKCDE", "HKCDN", "HKCDL"]
        .into_iter()
        .filter(|s| has(s))
        .collect();
    if !standing_segs.is_empty() {
        let formatted: Vec<String> = standing_segs.iter().map(|s| format!("`{s}`")).collect();
        out.push(format!("Standing orders ({})", formatted.join(", ")));
    }
    if has("HKVPP") || !bpd.vop_orders.is_empty() {
        if bpd.vop_orders.is_empty() {
            out.push("Verification of Payee (`HKVPP`)".to_string());
        } else {
            let orders: Vec<String> = bpd
                .vop_orders
                .iter()
                .map(|o| format!("`{}`", clean_inline(o)))
                .collect();
            out.push(format!(
                "Verification of Payee (`HKVPP`, required for {})",
                orders.join(", ")
            ));
        }
    }
    out
}

fn collect_tan_method_lines(bpd: &FinTsBpdView) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut lines = Vec::new();
    let mut push_method = |lines: &mut Vec<String>, code: &str, name: &str| {
        let code = clean_inline(code);
        if code.is_empty() || !seen.insert(code.clone()) {
            return;
        }
        let mut meta = Vec::new();
        if let Some(dk) = bpd.tan_methods.get(&code) {
            let dk = clean_inline(dk);
            if !dk.is_empty() {
                meta.push(dk);
            }
        }
        if let Some(ver) = bpd.tan_function_versions.get(&code) {
            meta.push(format!("HITANS v{ver}"));
        }
        let name = clean_inline(name);
        let label = if name.is_empty() {
            format!("`{code}`")
        } else {
            format!("`{code}`: {name}")
        };
        if meta.is_empty() {
            lines.push(label);
        } else {
            lines.push(format!("{label} ({})", meta.join(", ")));
        }
    };

    for (code, name) in &bpd.tan_functions {
        push_method(&mut lines, code, name);
    }
    // Include any HITANS methods present in `tan_methods` not already listed in `tan_functions`.
    for code in bpd.tan_methods.keys() {
        let fallback_name = if code == bpd.sec_func.trim() {
            bpd.tan_method_name.as_str()
        } else {
            ""
        };
        push_method(&mut lines, code, fallback_name);
    }
    if lines.is_empty() && !bpd.sec_func.trim().is_empty() {
        push_method(&mut lines, &bpd.sec_func, &bpd.tan_method_name);
    }
    if bpd.single_step {
        lines.push("Single-step dialog (`999`)".to_string());
    }
    lines
}

fn clean_inline(s: &str) -> String {
    s.replace(['\r', '\n'], " ").trim().to_string()
}

fn format_code_list(items: &[String]) -> String {
    items
        .iter()
        .map(|s| format!("`{}`", clean_inline(s)))
        .collect::<Vec<_>>()
        .join(", ")
}

#[allow(clippy::too_many_arguments)]
fn append_matrix_entry_snippet(
    out: &mut String,
    name: &str,
    kind: Option<ConnectorKind>,
    interface: Interface,
    official: Option<bool>,
    capabilities: &[Capability],
    status: Status,
    issues: &[u32],
    known_terms: &[String],
) {
    let bank_lower = name.to_lowercase();
    let filtered_terms: Vec<String> = known_terms
        .iter()
        .filter(|t| t.to_lowercase() != bank_lower)
        .cloned()
        .collect();
    let safe_name = sanitize_report_text(name.to_string(), filtered_terms);
    let escaped_name = safe_name.replace('\\', "\\\\").replace('"', "\\\"");
    let _ = writeln!(out, "MatrixEntry {{");
    let _ = writeln!(out, "    name: \"{escaped_name}\",");
    match kind {
        Some(k) => {
            let _ = writeln!(out, "    kind: Some(ConnectorKind::{k:?}),");
        }
        None => {
            let _ = writeln!(out, "    kind: None,");
        }
    }
    let _ = writeln!(out, "    interface: Interface::{interface:?},");
    let _ = writeln!(out, "    official: {official:?},");
    let caps_list: Vec<String> = capabilities
        .iter()
        .map(|c| format!("Capability::{c:?}"))
        .collect();
    let _ = writeln!(out, "    capabilities: &[{}],", caps_list.join(", "));
    let _ = writeln!(out, "    status: Status::{status:?},");
    let _ = writeln!(out, "    issues: &{issues:?},");
    let _ = writeln!(out, "}},");
}

fn get_setting(db: &Connection, key: &str) -> CoreResult<Option<String>> {
    Ok(db
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()?)
}

fn add_term(terms: &mut Vec<String>, value: &str) {
    let trimmed = value.trim();
    if trimmed.chars().count() >= 3 {
        terms.push(trimmed.to_string());
    }
}

/// Collects personal terms associated with this connection so `report_sanitizer`
/// can scrub them as defense-in-depth if any ever slipped into a bank text.
fn collect_connection_personal_terms(
    db: &Connection,
    connection_id: i64,
    login_name: &str,
    display_name: &str,
) -> CoreResult<Vec<String>> {
    let mut terms = Vec::new();
    add_term(&mut terms, login_name);
    add_term(&mut terms, display_name);
    if let Some(tan_medium) = get_setting(db, &format!("fints.tan_medium.{connection_id}"))? {
        add_term(&mut terms, &tan_medium);
    }
    if let Some(id) = get_setting(db, &format!("fints.customer_id.{connection_id}"))? {
        add_term(&mut terms, &id);
    }
    let mut stmt = db.prepare(
        "SELECT iban, account_number, external_ref, owner, name
           FROM accounts
          WHERE connection_id = ?1",
    )?;
    let rows = stmt.query_map([connection_id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (iban, account_number, external_ref, owner, name) = row?;
        add_term(&mut terms, &iban);
        add_term(&mut terms, &account_number);
        add_term(&mut terms, &external_ref);
        add_term(&mut terms, &owner);
        add_term(&mut terms, &name);
    }
    Ok(terms)
}

/// Shields FinTS TAN method labels like `"Smart-TAN HHD1.4"` or `"DKB TAN 2go"`
/// from `sync_log::scrub`'s `SPACED_PIN` rule while leaving 6+ digit TAN codes
/// (which `DIGITS` still scrubs) and all `known_terms`/IBANs/emails untouched.
fn shield_tan_method_label(line: &str) -> String {
    static TAN_LABEL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(TAN)(\s+[A-Za-z0-9][A-Za-z0-9._-]*)\b").unwrap());
    TAN_LABEL
        .replace_all(line, |c: &regex::Captures| {
            let suffix = c.get(2).map(|m| m.as_str()).unwrap_or("");
            let trimmed = suffix.trim();
            // Pure 6+ digit run looks like a real TAN secret: do not shield it.
            if trimmed.len() >= 6 && trimmed.bytes().all(|b| b.is_ascii_digit()) {
                c.get(0).map(|m| m.as_str()).unwrap_or("").to_string()
            } else {
                format!("__GC_TAN_WORD__{suffix}")
            }
        })
        .into_owned()
}

/// Passes the report through `report_sanitizer::sanitize_report_text` line by
/// line while preserving Markdown/Rust indentation and substituting verified
/// metadata slots (`SLOT_BLZ`, `SLOT_URL`, `SLOT_BPD_VER`) strictly after
/// sanitization.
fn sanitize_report_lines(
    raw: &str,
    known_terms: &[String],
    slots: &[(&'static str, String)],
) -> String {
    let mut out_lines = Vec::new();
    let mut in_rust_snippet = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == "```rust" {
            in_rust_snippet = true;
            out_lines.push(line.to_string());
            continue;
        }
        if in_rust_snippet {
            if trimmed == "```" {
                in_rust_snippet = false;
            }
            // Fixed Rust MatrixEntry template: interpolated `name` was already sanitized
            // individually in `append_matrix_entry_snippet`, so field names like `name:`
            // are never mangled by personal-term replacement.
            out_lines.push(line.to_string());
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        let body = &line[indent..];
        if body.is_empty() {
            out_lines.push(String::new());
            continue;
        }
        let shielded = shield_tan_method_label(body);
        let cleaned =
            sanitize_report_text(shielded, known_terms.to_vec()).replace("__GC_TAN_WORD__", "TAN");
        let mut restored = format!("{}{cleaned}", " ".repeat(indent));
        for (slot, value) in slots {
            if restored.contains(slot) {
                restored = restored.replace(slot, value);
            }
        }
        out_lines.push(restored);
    }
    out_lines.join("\n")
}

#[cfg(test)]
mod tests {
    use rusqlite::params;

    use crate::error::CoreError;
    use crate::models::{AccountKind, ConnectorKind};
    use crate::vault::Vault;

    fn test_vault() -> (crate::test_support::TempDir, std::sync::Arc<Vault>) {
        let dir = crate::test_support::TempDir::new("cap-export");
        let v = Vault::open(dir.join("v.db").to_string_lossy().into(), vec![6; 32])
            .expect("open test vault");
        (dir, v)
    }

    fn insert_connection(
        v: &Vault,
        connector: &str,
        display_name: &str,
        login_name: &str,
        bank_code: &str,
        state_json: &str,
    ) -> i64 {
        let db = v.db().expect("db");
        db.execute(
            "INSERT INTO bank_connections (connector, display_name, login_name, bank_code, state_json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![connector, display_name, login_name, bank_code, state_json],
        )
        .expect("insert connection");
        db.last_insert_rowid()
    }

    #[test]
    fn fints_full_bpd_maps_all_capabilities_and_formats() {
        let (_dir, v) = test_vault();
        let state = serde_json::json!({
            "system_id": "SYS9876543210",
            "sec_func": "946",
            "tan_method_name": "SecureGo plus",
            "tan_medium": "iPhone von Erika",
            "tan_functions": [
                ["946", "SecureGo plus"],
                ["972", "Smart-TAN HHD1.4"],
                ["921", "DKB TAN 2go"]
            ],
            "tan_methods": {
                "946": { "dk_method": "Decoupled", "max_polls": 60, "first_wait": 5, "next_wait": 2 },
                "972": { "dk_method": "HHD", "max_polls": 0, "first_wait": 0, "next_wait": 0 }
            },
            "tan_function_versions": { "946": 7, "972": 6 },
            "tan_required": { "HKCCS": true, "HKIPZ": true, "HKSAL": false },
            "kaz_storage_days": 90,
            "caz_storage_days": 180,
            "bpd_version": "20260401",
            "versions": {
                "HKSAL": [7, 6],
                "HKKAZ": [7],
                "HKCAZ": [1],
                "HKWPD": [6],
                "HKCCS": [1],
                "HKIPZ": [1],
                "HKCCM": [1],
                "HKCUM": [1],
                "HKCSE": [1],
                "HKDSE": [1],
                "HKBME": [1],
                "HKCDB": [1],
                "HKCDE": [1],
                "HKEKA": [5],
                "HKEKP": [2],
                "HKVPP": [1]
            },
            "pain_formats": {
                "HKCCS": ["urn:iso:std:iso:20022:tech:xsd:pain.001.001.09"],
                "HKIPZ": ["urn:iso:std:iso:20022:tech:xsd:pain.001.001.09"]
            },
            "camt_formats": ["urn:iso:std:iso:20022:tech:xsd:camt.052.001.08"],
            "hkeka_formats": { "5": ["1", "3"] },
            "vop_orders": ["HKCCS", "HKIPZ"]
        })
        .to_string();

        // Trailing slash in stored directory URL must still match built-in directory
        v.set_setting(
            "fints.url.52090000".into(),
            "https://fints1.atruvia.de/cgi-bin/hbciservlet/".into(),
        )
        .expect("set url");

        let id = insert_connection(
            &v,
            "fints:52090000",
            "Mein Volksbank Konto",
            "vrnetkey12345",
            "52090000",
            &state,
        );

        let report = v
            .export_connection_capabilities(id)
            .expect("export capabilities");

        assert!(report.contains("`52090000`"), "{report}");
        assert!(report.contains("Volksbank Kassel"), "{report}");
        assert!(
            report.contains("`https://fints1.atruvia.de/cgi-bin/hbciservlet`"),
            "{report}"
        );
        assert!(report.contains("`20260401`"), "{report}");
        assert!(report.contains("`HKKAZ`: 90 d, `HKCAZ`: 180 d"), "{report}");
        for cap in [
            "Capability::Transactions",
            "Capability::Balances",
            "Capability::Securities",
            "Capability::Transfers",
            "Capability::StandingOrders",
            "Capability::Documents",
        ] {
            assert!(report.contains(cap), "missing {cap} in:\n{report}");
        }
        assert!(report.contains("SEPA Instant (`HKIPZ`)"), "{report}");
        assert!(report.contains("SEPA batch transfer (`HKCCM`)"), "{report}");
        assert!(
            report.contains("SEPA internal transfer (`HKCUM`)"),
            "{report}"
        );
        assert!(
            report.contains("SEPA scheduled transfer (`HKCSE`)"),
            "{report}"
        );
        assert!(
            report.contains("`HKDSE`") && report.contains("`HKBME`"),
            "{report}"
        );
        assert!(
            report.contains("`946`: SecureGo plus (Decoupled, HITANS v7)"),
            "{report}"
        );
        assert!(
            report.contains("`972`: Smart-TAN HHD1.4 (HHD, HITANS v6)"),
            "{report}"
        );
        assert!(report.contains("`921`: DKB TAN 2go"), "{report}");
        assert!(
            report.contains("#### TAN Required (HIPINS)") && report.contains("`HKCCS`, `HKIPZ`"),
            "{report}"
        );
        assert!(report.contains("pain.001.001.09"), "{report}");
        assert!(report.contains("camt.052.001.08"), "{report}");
        assert!(report.contains("MatrixEntry {"), "{report}");
        assert!(
            report.contains("    interface: Interface::Fints,"),
            "{report}"
        );
        // Must never leak personal fields
        assert!(!report.contains("vrnetkey12345"), "{report}");
        assert!(!report.contains("iPhone von Erika"), "{report}");
        assert!(!report.contains("SYS9876543210"), "{report}");
        assert!(!report.contains("Mein Volksbank Konto"), "{report}");
    }

    #[test]
    fn fints_card_only_hkkku_maps_read_only_capabilities() {
        let (_dir, v) = test_vault();
        let state = serde_json::json!({
            "bpd_version": "7",
            "versions": {
                "HKKKU": [1],
                "HKTAN": [7]
            },
            "tan_functions": [["921", "photoTAN"]]
        })
        .to_string();

        let id = insert_connection(
            &v,
            "fints:50070439",
            "Kreditkarte",
            "carduser",
            "50070439",
            &state,
        );

        let report = v
            .export_connection_capabilities(id)
            .expect("export capabilities");

        assert!(report.contains("Capability::Transactions"), "{report}");
        assert!(report.contains("Capability::Balances"), "{report}");
        assert!(!report.contains("Capability::Transfers"), "{report}");
        assert!(!report.contains("Capability::Securities"), "{report}");
        assert!(!report.contains("Capability::StandingOrders"), "{report}");
        assert!(!report.contains("Capability::Documents"), "{report}");
        assert!(report.contains("`HKKKU` (v1)"), "{report}");
        assert!(report.contains("kind: None,"), "{report}");
    }

    #[test]
    fn hkeka_mt940_only_and_unimplemented_versions_are_not_claimed() {
        let (_dir, v) = test_vault();

        // HKEKA v5 with only format "1" (MT940), no HKEKP, and unimplemented HKWPD v99
        let mt940_only = serde_json::json!({
            "bpd_version": "12",
            "versions": {
                "HKSAL": [7],
                "HKKAZ": [7],
                "HKEKA": [5],
                "HKWPD": [99]
            },
            "hkeka_formats": { "5": ["1"] }
        })
        .to_string();
        let id1 = insert_connection(
            &v,
            "fints:52090000",
            "Sparkasse",
            "u1",
            "52090000",
            &mt940_only,
        );
        let r1 = v.export_connection_capabilities(id1).expect("report 1");
        assert!(r1.contains("Capability::Balances"), "{r1}");
        assert!(r1.contains("Capability::Transactions"), "{r1}");
        assert!(!r1.contains("Capability::Documents"), "{r1}");
        assert!(!r1.contains("Capability::Securities"), "{r1}");

        // HKEKA v5 with format "3" (PDF) -> Documents IS mapped
        let pdf_enabled = serde_json::json!({
            "bpd_version": "12",
            "versions": {
                "HKSAL": [7],
                "HKEKA": [5]
            },
            "hkeka_formats": { "5": ["1", "3"] }
        })
        .to_string();
        let id2 = insert_connection(
            &v,
            "fints:52090000",
            "Sparkasse 2",
            "u2",
            "52090000",
            &pdf_enabled,
        );
        let r2 = v.export_connection_capabilities(id2).expect("report 2");
        assert!(r2.contains("Capability::Documents"), "{r2}");
    }

    #[test]
    fn fints_without_cached_bpd_or_empty_versions_handled_gracefully() {
        let (_dir, v) = test_vault();
        let id = insert_connection(
            &v,
            "fints:50050201",
            "1822direkt Privat",
            "mylogin99",
            "50050201",
            "{}",
        );

        let report = v
            .export_connection_capabilities(id)
            .expect("export capabilities");

        assert!(report.contains("50050201"), "{report}");
        assert!(report.contains("not cached yet"), "{report}");
        assert!(report.contains("run one sync first"), "{report}");
        assert!(!report.contains("MatrixEntry {"), "{report}");
        assert!(!report.contains("mylogin99"), "{report}");

        // BPD version present but versions map empty -> no invalid `capabilities: &[]` snippet
        let id_empty = insert_connection(
            &v,
            "fints:50050201",
            "1822direkt Empty",
            "mylogin100",
            "50050201",
            r#"{"bpd_version":"5","versions":{}}"#,
        );
        let empty_report = v
            .export_connection_capabilities(id_empty)
            .expect("empty versions report");
        assert!(!empty_report.contains("MatrixEntry {"), "{empty_report}");
        assert!(
            !empty_report.contains("capabilities: &[]"),
            "{empty_report}"
        );
    }

    #[test]
    fn non_fints_and_hybrid_connections_report_accurate_mode() {
        let (_dir, v) = test_vault();

        // Enable Banking generic bank matching an existing matrix row ("N26" -> Verified)
        let n26_id = insert_connection(
            &v,
            "enablebanking:DE:N26",
            "Mein N26",
            "user@example.com",
            "",
            r#"{"session_id":"secret-session-123456"}"#,
        );
        let n26_report = v
            .export_connection_capabilities(n26_id)
            .expect("n26 report");
        assert!(
            n26_report.contains("Interface::EnableBanking"),
            "{n26_report}"
        );
        assert!(
            n26_report.contains("status: Status::Verified,"),
            "{n26_report}"
        );
        assert!(
            !n26_report.contains("secret-session-123456"),
            "{n26_report}"
        );

        // Enable Banking unknown ASPSP -> snippet defaults to Status::TestingWanted (not Limited)
        let new_eb_id = insert_connection(
            &v,
            "enablebanking:DE:MyNewNeobank",
            "Neobank",
            "user2@example.com",
            "",
            "{}",
        );
        let new_eb_report = v
            .export_connection_capabilities(new_eb_id)
            .expect("new eb report");
        assert!(
            new_eb_report.contains("Enable Banking ASPSP:** `MyNewNeobank`"),
            "{new_eb_report}"
        );
        assert!(new_eb_report.contains("Country:** `DE`"), "{new_eb_report}");
        assert!(
            new_eb_report.contains("status: Status::TestingWanted,"),
            "{new_eb_report}"
        );

        // AmericanExpress in default Web-Portal mode (no opt-in)
        let amex_id = insert_connection(
            &v,
            ConnectorKind::AmericanExpress.as_str(),
            "Amex Gold",
            "amexuser",
            "",
            "{}",
        );
        let amex_portal = v
            .export_connection_capabilities(amex_id)
            .expect("amex portal");
        assert!(
            amex_portal.contains("Interface::WebPortal"),
            "{amex_portal}"
        );
        assert!(
            amex_portal.contains("Official interface:** `false`"),
            "{amex_portal}"
        );
        assert!(
            amex_portal.contains("Capability::Documents"),
            "{amex_portal}"
        );
        assert!(
            !amex_portal.contains("Enable Banking ASPSP"),
            "{amex_portal}"
        );

        // AmericanExpress opted into Enable Banking with credentials
        v.set_setting("enablebanking.use.amex".into(), "1".into())
            .unwrap();
        v.set_setting("enablebanking.application_id".into(), "app-123".into())
            .unwrap();
        v.set_setting(
            "enablebanking.private_key_pem".into(),
            "-----BEGIN PRIVATE KEY-----\nTEST\n-----END PRIVATE KEY-----".into(),
        )
        .unwrap();
        let amex_eb = v.export_connection_capabilities(amex_id).expect("amex eb");
        assert!(amex_eb.contains("Interface::EnableBanking"), "{amex_eb}");
        assert!(
            amex_eb.contains("Official interface:** `true`"),
            "{amex_eb}"
        );
        assert!(
            amex_eb.contains("Enable Banking ASPSP:** `American Express`"),
            "{amex_eb}"
        );
        assert!(!amex_eb.contains("Capability::Documents"), "{amex_eb}");

        // AmazonVisa in default Web-Portal mode (opt-in is for amex, not amazonvisa)
        let visa_id = insert_connection(
            &v,
            ConnectorKind::AmazonVisa.as_str(),
            "Amazon Visa",
            "visauser",
            "",
            "{}",
        );
        let visa_portal = v
            .export_connection_capabilities(visa_id)
            .expect("visa portal");
        assert!(
            visa_portal.contains("Interface::WebPortal"),
            "{visa_portal}"
        );
        assert!(
            visa_portal.contains("Capability::Documents"),
            "{visa_portal}"
        );
        assert!(
            !visa_portal.contains("Enable Banking ASPSP"),
            "{visa_portal}"
        );

        // Official REST API (comdirect)
        let cd_id = insert_connection(
            &v,
            ConnectorKind::Comdirect.as_str(),
            "comdirect",
            "12345678",
            "20041111",
            "{}",
        );
        let cd_report = v
            .export_connection_capabilities(cd_id)
            .expect("comdirect report");
        assert!(cd_report.contains("Interface::RestApi"), "{cd_report}");
        assert!(
            cd_report.contains("ConnectorKind::Comdirect"),
            "{cd_report}"
        );
        assert!(
            cd_report.contains("Capability::SecurityTransactions"),
            "{cd_report}"
        );
        assert!(!cd_report.contains("12345678"), "{cd_report}");

        // DirectPortal (Trade Republic)
        let tr_id = insert_connection(
            &v,
            ConnectorKind::TradeRepublic.as_str(),
            "Trade Republic",
            "+491701234567",
            "",
            "{}",
        );
        let tr_report = v.export_connection_capabilities(tr_id).expect("tr report");
        assert!(tr_report.contains("Interface::DirectPortal"), "{tr_report}");
        assert!(
            tr_report.contains("Official interface:** `false`"),
            "{tr_report}"
        );
        assert!(!tr_report.contains("+491701234567"), "{tr_report}");
    }

    #[test]
    fn privacy_never_leaks_same_bank_iban_blz_login_custom_url_or_account_names() {
        let (_dir, v) = test_vault();
        // Inject a same-bank IBAN (containing the connection's BLZ 52090000), a login containing
        // the BLZ (5209000012345), display_name, account name, tan_medium, email, and amount.
        let state = serde_json::json!({
            "system_id": "CUSTSYS99887766",
            "sec_func": "946",
            "tan_method_name": "SecureGo plus",
            "tan_medium": "Pixel 9 von Max Mustermann",
            "tan_functions": [
                [
                    "946",
                    "SecureGo plus DE89520900000532013000 5209000012345 Girokonto Geheim max.mustermann@example.org 1.234,56 EUR"
                ]
            ],
            "bpd_version": "19",
            "versions": {
                "HKSAL": [7],
                "HKKAZ": [7]
            }
        })
        .to_string();

        let id = insert_connection(
            &v,
            "fints:52090000",
            "Max Mustermann Privat",
            "5209000012345",
            "52090000",
            &state,
        );
        v.set_setting(format!("fints.tan_medium.{id}"), "iPad Pro von Max".into())
            .expect("set tan_medium");
        // Custom URL with embedded credentials, private host, path, and query token
        v.set_setting(
            "fints.url.52090000".into(),
            "https://user:p!ss@private.bank.internal/users/5209000012345/fints?token=abc123456"
                .into(),
        )
        .expect("set custom url");

        let db = v.db().expect("db");
        db.execute(
            "INSERT INTO account_groups (name) VALUES ('Girokonten')",
            [],
        )
        .expect("insert group");
        let group_id = db.last_insert_rowid();
        db.execute(
            "INSERT INTO accounts (connection_id, group_id, external_ref, name, owner, iban, account_number, kind, balance_cents)
             VALUES (?1, ?2, 'DE89520900000532013000', 'Girokonto Geheim', 'Max Mustermann', 'DE89520900000532013000', '0532013000', ?3, 9876543)",
            params![id, group_id, AccountKind::Checking.as_str()],
        )
        .expect("insert account");
        drop(db);

        let report = v
            .export_connection_capabilities(id)
            .expect("export capabilities");

        for secret in [
            "DE89520900000532013000",
            "0532013000",
            "5209000012345",
            "Max Mustermann",
            "Girokonto Geheim",
            "Pixel 9 von Max Mustermann",
            "iPad Pro von Max",
            "CUSTSYS99887766",
            "max.mustermann@example.org",
            "1.234,56",
            "9876543",
            "user:p!ss",
            "private.bank.internal",
            "token=abc123456",
        ] {
            assert!(
                !report.contains(secret),
                "leaked sensitive value {secret:?} in:\n{report}"
            );
        }
        // Custom URL is replaced cleanly without credentials/host/path or broken backticks
        assert!(report.contains("- **FinTS URL:** (custom URL)"), "{report}");
        // BLZ is still preserved on its own metadata line
        assert!(report.contains("- **BLZ:** `52090000`"), "{report}");
    }

    #[test]
    fn missing_deleted_large_bpd_and_null_state_fields_are_handled() {
        let (_dir, v) = test_vault();

        // Missing connection -> NotFound
        assert!(matches!(
            v.export_connection_capabilities(99999),
            Err(CoreError::NotFound { .. })
        ));

        // Soft-deleted connection -> NotFound
        let del_id = insert_connection(&v, "fints:52090000", "Deleted", "u", "52090000", "{}");
        v.db()
            .unwrap()
            .execute(
                "UPDATE bank_connections SET deleted_ms = 12345 WHERE id = ?1",
                [del_id],
            )
            .unwrap();
        assert!(matches!(
            v.export_connection_capabilities(del_id),
            Err(CoreError::NotFound { .. })
        ));

        // 110+ BPD segments -> wrapped across multiple lines, no truncation
        let mut versions = serde_json::Map::new();
        versions.insert("HKSAL".into(), serde_json::json!([7]));
        versions.insert("HKKAZ".into(), serde_json::json!([7]));
        for i in 0..110u32 {
            let a = (b'A' + ((i / 26) % 26) as u8) as char;
            let b = (b'A' + (i % 26) as u8) as char;
            versions.insert(format!("HKX{a}{b}"), serde_json::json!([1, 2]));
        }
        let large_state = serde_json::json!({
            "bpd_version": "55",
            "versions": versions
        })
        .to_string();
        let large_id = insert_connection(
            &v,
            "fints:52090000",
            "BigBank",
            "u3",
            "52090000",
            &large_state,
        );
        let large_report = v
            .export_connection_capabilities(large_id)
            .expect("large bpd report");
        assert!(large_report.contains("`HKXAA` (v1, v2)"), "{large_report}");
        assert!(large_report.contains("`HKXEF` (v1, v2)"), "{large_report}");
        assert!(
            large_report.lines().all(|l| l.chars().count() < 500),
            "expected wrapped lines well below scrub's 2000-char cap"
        );

        // Null fields in state_json must not drop BPD or tan_medium redaction
        let null_state = serde_json::json!({
            "bpd_version": "33",
            "versions": { "HKSAL": [7] },
            "pain_formats": null,
            "camt_formats": null,
            "tan_methods": null,
            "tan_medium": "SecretDeviceName",
            "tan_functions": [["946", "SecureGo plus SecretDeviceName"]]
        })
        .to_string();
        let null_id = insert_connection(
            &v,
            "fints:52090000",
            "NullTest",
            "u4",
            "52090000",
            &null_state,
        );
        let null_report = v
            .export_connection_capabilities(null_id)
            .expect("null fields report");
        assert!(null_report.contains("`33`"), "{null_report}");
        assert!(
            null_report.contains("Capability::Balances"),
            "{null_report}"
        );
        assert!(!null_report.contains("SecretDeviceName"), "{null_report}");
    }

    #[test]
    fn rah10_empty_hkeka_hkcse_demo_and_rust_field_names() {
        let (_dir, v) = test_vault();

        // 1. Empty HKEKA format list (e.g. v5 HIEKAS with flags but no formats) must NOT map Documents.
        let id_empty_hkeka = insert_connection(
            &v,
            "fints:10010010",
            "name",
            "user1",
            "10010010",
            &serde_json::json!({
                "bpd_version": "7",
                "versions": { "HKSAL": [7], "HKEKA": [5], "HKCSE": [1] },
                "hkeka_formats": { "5": [] }
            })
            .to_string(),
        );
        let rep = v.export_connection_capabilities(id_empty_hkeka).unwrap();
        assert!(!rep.contains("Capability::Documents"), "{rep}");
        // HKCSE v1 maps Transfers even without HKCCS/HKIPZ.
        assert!(rep.contains("Capability::Transfers"), "{rep}");
        // Connection display_name == "name" must not mangle the Rust `name:` field in MatrixEntry.
        assert!(rep.contains("    name: \""), "{rep}");

        // 2. RAH-10 connection must omit FinTS URL even when fints.url.<blz> exists.
        v.set_setting(
            "fints.url.52090000".into(),
            "https://fints1.atruvia.de/cgi-bin/hbciservlet".into(),
        )
        .unwrap();
        let id_rah10 = insert_connection(
            &v,
            "fints:52090000:rah10",
            "Volksbank RAH-10",
            "user2",
            "52090000",
            &serde_json::json!({
                "bpd_version": "10",
                "versions": { "HKSAL": [7] }
            })
            .to_string(),
        );
        let rep_rah10 = v.export_connection_capabilities(id_rah10).unwrap();
        assert!(
            rep_rah10.contains("FinTS 3.0 RAH-10 (keyfile)"),
            "{rep_rah10}"
        );
        assert!(!rep_rah10.contains("**FinTS URL:**"), "{rep_rah10}");

        // 3. Demo BPD fixture carries a clear Demo marker.
        let id_demo = insert_connection(
            &v,
            "fints:52090000",
            "Demo Bank",
            "demo-user",
            "52090000",
            &serde_json::json!({
                "demo": true,
                "bpd_version": "42",
                "versions": { "HKSAL": [7] }
            })
            .to_string(),
        );
        let rep_demo = v.export_connection_capabilities(id_demo).unwrap();
        assert!(rep_demo.contains("(FinTS · Demo)"), "{rep_demo}");
        assert!(rep_demo.contains("Fictional BPD fixture"), "{rep_demo}");
    }
}
