//! MCP adapter for GiroCrab's local analysis interface (#136, PoC part 3).
//!
//! An MCP client starts `girocrab-mcp` and speaks JSON-RPC 2.0 over stdio, one
//! message per line. Each tool call becomes one request on the socket or pipe the app
//! serves (`docs/local-api.md`). This program never opens the vault: it only
//! forwards, and whatever the app refuses (locked, turned off, wrong key)
//! comes back as a tool error the assistant can explain to the user.
//!
//! Read-only, except `set_category`, `set_tags`, `set_splits` and `create_rule`,
//! which the app answers only while the user allows each kind of edit (else `read_only`).
//!
//! Only the subset of MCP a tool server needs: `initialize`, `ping`,
//! `tools/list`, `tools/call`; notifications are accepted and ignored.

use serde_json::{Map, Value, json};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// MCP revisions this adapter speaks, newest first. A client asking for one of
/// them gets it; any other request is answered with the newest.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// From this MCP revision on, results also carry `structuredContent` (MCP
/// revisions are ISO dates, so they compare as text).
const STRUCTURED_FROM: &str = "2025-06-18";

/// Version of the socket protocol (`"v"` of every request); pinned to the
/// core's by a test.
pub const API_VERSION: u32 = 1;
/// `busy` or no answer (app at its connection limit, closing): tries after
/// the first. A busy server hasn't read the request. After a lost reply,
/// retry only reads and, on Unix, the two idempotent edits.
const RETRIES: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_millis(250);
/// One request on the socket, also while the app paces requests.
const IO_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Config {
    pub socket: PathBuf,
    /// The access key from GiroCrab (Settings › Analysis), or why there is none
    /// (told to the user on every tool call instead of refusing to start).
    pub token: Result<String, String>,
}

/// The message for a missing key.
pub fn no_token() -> String {
    format!(
        "No access key configured. Create one in GiroCrab ({SETTINGS}) and set \
         GIROCRAB_API_TOKEN in this program's configuration."
    )
}

/// One MCP tool and the socket method behind it.
struct Tool {
    name: &'static str,
    method: &'static str,
    description: &'static str,
    schema: fn() -> Value,
    access: Access,
}

/// What a tool does to the user's data, for the MCP annotations.
#[derive(Clone, Copy, PartialEq)]
enum Access {
    Read,
    /// Changes bookings (category, tags): destructive, since `set_category` can
    /// replace a category the user set by hand; the same call again leaves the same state.
    Edit,
    /// Replaces or removes splits: destructive and not safely idempotent across retries
    /// (omitted `category_id` inherits the booking's category only while unsplit).
    EditNonIdempotent,
    /// Adds something (a rule): not destructive, but every call adds another one.
    Create,
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "get_info",
        method: "info",
        description: "What GiroCrab shares: API version, number of shared accounts, which \
            text fields are shared, and the time of the last bank sync (Unix seconds).",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "list_accounts",
        method: "accounts",
        description: "The shared accounts with name, bank, kind, currency, balance in cents \
            (balance_cents) and its date, and the last sync. offline is true for an account \
            without a bank connection that takes bookings entered by hand; an archived one \
            keeps offline=true but takes no new bookings in the app. IBAN and account number \
            only when the user shares them.",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "list_categories",
        method: "categories",
        description: "The category tree: id, parent_id, name, full path (\"Housing › Rent\"), \
            depth and the role in analytics (consumption, income, salary, investment, loan, \
            neutral): role as set on the category (null = the one above applies; consumption \
            at the top), effective_role = the role that counts. Not the same values as a \
            booking's flow (bookings of a neutral category read transfer). Bookings refer \
            to categories by id.",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "list_transactions",
        method: "transactions",
        description: "Bookings of the shared accounts, newest first. Amounts in cents \
            (amount_cents, negative = outgoing), dates as YYYY-MM-DD, stable ids. Pass \
            next_cursor back as cursor for the next page; no next_cursor = last page. A split \
            booking has flow split and lists its parts (amount_cents, category_id, \
            category_path, flow, tags), which count instead of it; its tags are those of \
            all parts. Text \
            fields the user does not share are missing; IBANs and long numbers in texts are \
            masked unless account numbers are shared. search finds only what the user shares: \
            it skips missing fields and masked numbers.",
        schema: transaction_schema,
        access: Access::Read,
    },
    Tool {
        name: "get_summary",
        method: "summary",
        description: "Totals for a date range of at most three years, calculated by GiroCrab \
            (amounts in cents). totals: income and expenses per currency like the app's \
            tiles (transfers between own accounts are neutral, refunds reduce expenses). \
            by_category: net sum per category like the app's category list (transfers and \
            loan payments included).",
        schema: summary_schema,
        access: Access::Read,
    },
    Tool {
        name: "list_tags",
        method: "tags",
        description: "The user's tags: id, name and how many bookings carry each.",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "set_category",
        method: "set_category",
        description: "Sets the category of bookings (ids from list_transactions, at most 500), \
            or removes it with category_id null. Only works while the user allows edits in \
            GiroCrab. list_transactions shows who set a category (category_source): rule = an \
            auto-categorisation rule, manual = the user. Categories the user set by hand are \
            kept (status skipped_manual) unless overwrite_manual is true; only overwrite them \
            when the user asked for it. A category set here counts as set by hand, so rules no \
            longer change it. The result lists each booking with status changed, unchanged, \
            skipped_manual, split (the category belongs to its parts) or not_found, and the \
            previous category and source.",
        schema: set_category_schema,
        access: Access::Edit,
    },
    Tool {
        name: "set_tags",
        method: "set_tags",
        description: "Adds tags to bookings and removes tags from them by name (ids from \
            list_transactions, at most 500). A tag in add that does not exist yet is created \
            (created_tags); names are matched without regard to case. Only works while the \
            user allows edits in GiroCrab. The result lists each booking with status changed, \
            unchanged, split (the tags belong to its parts) or not_found.",
        schema: set_tags_schema,
        access: Access::Edit,
    },
    Tool {
        name: "set_splits",
        method: "set_splits",
        description: "Replaces the split parts of one booking (id from list_transactions), \
            or removes the split when parts is empty (leaving the booking uncategorized; call \
            set_category afterwards if needed). Only works while the user allows changing \
            splits in GiroCrab (allows_split_edits). Part amounts must be non-zero and add up \
            to the booking's amount_cents (at least two parts when non-empty). Pass a part's \
            uuid from list_transactions to keep its identity (and part tags/links); omit \
            category_id on a retained part to keep its category, or when first splitting a \
            booking to inherit the booking's category (a new part of an already split booking \
            gets none), or pass null for uncategorized; omit note on a retained part to preserve its existing note, \
            or pass null to clear it. Bookings with a manually set category require \
            overwrite_manual: true. A booking that is already split needs expected_split_state: \
            its split_state from list_transactions. On a conflict error nothing was changed: \
            read the booking again and check the edit against its current parts before \
            repeating it. Returns the updated booking in list_transactions format.",
        schema: set_splits_schema,
        access: Access::EditNonIdempotent,
    },
    Tool {
        name: "list_rules",
        method: "rules",
        description: "The auto-categorisation rules that can reach a shared account, in the \
            order GiroCrab tries them (priority, lower first): name, category_id (null = the \
            rule only adds tags), field it matches (any = payee, purpose and booking text), \
            match_kind (keyword = words separated by |, regex, expression = search \
            expression), pattern, amount limits in cents, account_ids (only shared ones; \
            empty = all accounts), enabled, match_count (bookings on shared accounts it \
            categorised) and tags. name and pattern are null when they would show text \
            fields the user does not share.",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "list_account_groups",
        method: "account_groups",
        description: "The user's own account groups as far as the shared accounts show \
            them. groups is a flattened tree (a group's subgroups follow it): id, parent_id \
            (null = top level), name, depth, position among the listed groups of the same \
            parent, symbol, color (#RRGGBB or null) and account_ids, the group's own shared \
            accounts in the order GiroCrab shows them (ids as in list_accounts). \
            ungrouped_account_ids are the shared accounts in no group. A group \
            without a shared account, itself or in a subgroup, is not listed.",
        schema: no_arguments,
        access: Access::Read,
    },
    Tool {
        name: "create_rule",
        method: "create_rule",
        description: "Adds an auto-categorisation rule for the given shared accounts \
            (account_ids is required). Only works while the user allows creating rules in \
            GiroCrab and only on text fields the user shares. While account numbers are not \
            shared (get_info: shares_account_numbers), only keyword rules can be created whose \
            pattern holds no digit and whose every keyword holds a letter; regex and \
            expression rules, digits in the pattern and the field counterparty_iban need \
            account numbers shared. The rule runs after all \
            existing rules, except a transfer rule (counter_booking) at the end of the list, \
            and on later bank syncs on new bookings; on stored ones only in exceptions, for \
            example when the bank completes them later. With apply uncategorized it also \
            categorises (and tags) the matching bookings that have no category yet and \
            reports how many changed (changed_transactions); categories already set stay. \
            Check the pattern with list_transactions first and create a rule only when the \
            user asked for it: every call adds another rule.",
        schema: create_rule_schema,
        access: Access::Create,
    },
];

fn no_arguments() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

fn date(description: &str) -> Value {
    json!({ "type": "string", "pattern": "^\\d{4}-\\d{2}-\\d{2}$", "description": description })
}

fn account_ids() -> Value {
    json!({
        "type": "array", "items": { "type": "integer" },
        "description": "Only these shared accounts (default: all shared accounts)"
    })
}

fn transaction_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "account_ids": account_ids(),
            "date_from": date("First booking date, inclusive"),
            "date_to": date("Last booking date, inclusive"),
            "category_id": { "type": "integer", "description": "Only this category" },
            "include_subcategories": {
                "type": "boolean", "description": "With category_id: also its subcategories (default true)"
            },
            "uncategorized_only": { "type": "boolean", "description": "Only bookings without a category" },
            "direction": { "type": "string", "enum": ["income", "expense", "all"] },
            "search": { "type": "string", "description": "Words that must all occur in what the user shares: payee, purpose, booking text, IBANs, account numbers, notes, account or category names (also of split parts), or be the amount. With payee, purpose, numbers and notes all shared, only 6+ digits or a whole IBAN are looked up in IBANs and account numbers only" },
            "cursor": { "type": "string", "description": "next_cursor of the previous page" },
            "limit": { "type": "integer", "minimum": 1, "maximum": 500, "description": "Page size (default 100)" }
        },
        "additionalProperties": false
    })
}

fn summary_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "date_from": date("First day, inclusive"),
            "date_to": date("Last day, inclusive (at most three years after date_from)"),
            "account_ids": account_ids()
        },
        "required": ["date_from", "date_to"],
        "additionalProperties": false
    })
}

fn transaction_ids() -> Value {
    json!({
        "type": "array", "items": { "type": "integer" }, "minItems": 1, "maxItems": 500,
        "description": "Ids of bookings on shared accounts (from list_transactions)"
    })
}

fn set_category_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "transaction_ids": transaction_ids(),
            "category_id": {
                "type": ["integer", "null"],
                "description": "Category from list_categories; null removes the category"
            },
            "overwrite_manual": {
                "type": "boolean",
                "description": "Also replace categories the user set by hand (default false)"
            }
        },
        "required": ["transaction_ids", "category_id"],
        "additionalProperties": false
    })
}

fn set_tags_schema() -> Value {
    let names =
        |what: &str| json!({ "type": "array", "items": { "type": "string" }, "description": what });
    json!({
        "type": "object",
        "properties": {
            "transaction_ids": transaction_ids(),
            "add": names("Tag names to add; missing tags are created"),
            "remove": names("Tag names to remove; unknown names are ignored")
        },
        "required": ["transaction_ids"],
        "additionalProperties": false
    })
}

fn set_splits_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "transaction_id": {
                "type": "integer",
                "description": "Id of one booking on a shared account (from list_transactions)"
            },
            "parts": {
                "type": "array",
                "description": "Replacement parts (at least two, summing to the booking's amount_cents); empty array removes the split",
                "items": {
                    "type": "object",
                    "properties": {
                        "uuid": {
                            "type": ["string", "null"],
                            "description": "Existing part uuid to retain; omit or null for a new part"
                        },
                        "amount_cents": {
                            "type": "integer",
                            "description": "Signed part amount in cents (non-zero; negative = outflow)"
                        },
                        "category_id": {
                            "type": ["integer", "null"],
                            "description": "Category from list_categories; omit on a retained uuid to keep its category, or when first splitting to inherit the booking's category; null for uncategorized"
                        },
                        "tags": {
                            "type": "array", "items": {"type": "string"},
                            "description": "Replace this part's tags by existing names (requires allows_edits too). [] clears, omit to retain or inherit."
                        },
                        "note": {
                            "type": ["string", "null"],
                            "description": "Optional note for this part; omit on a retained uuid to preserve its existing note, pass null to clear"
                        }
                    },
                    "required": ["amount_cents"],
                    "additionalProperties": false
                }
            },
            "expected_split_state": {
                "type": ["string", "null"],
                "description": "split_state of the booking from list_transactions; required when it is already split"
            },
            "overwrite_manual": {
                "type": "boolean",
                "description": "Also replace a whole-booking category the user set by hand (default false)"
            }
        },
        "required": ["transaction_id", "parts"],
        "additionalProperties": false
    })
}

fn create_rule_schema() -> Value {
    let cents = |what: &str| json!({ "type": ["integer", "null"], "description": what });
    json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "maxLength": 200, "description": "Name shown in GiroCrab's rule list" },
            "category_id": {
                "type": ["integer", "null"],
                "description": "Category from list_categories; null for a rule that only adds tags"
            },
            "field": {
                "type": "string", "enum": ["any", "counterparty", "purpose", "booking_text", "counterparty_iban"],
                "description": "Text the pattern is matched against (default any: payee, purpose and booking text)"
            },
            "match_kind": {
                "type": "string", "enum": ["keyword", "regex", "expression"],
                "description": "keyword: literal words separated by |, a comma or a line break, any of them matches (default); regex; expression: a search expression over all fields"
            },
            "pattern": { "type": "string", "maxLength": 1000, "description": "What the rule looks for, e.g. \"REWE|EDEKA\"" },
            "case_sensitive": { "type": "boolean", "description": "Default false" },
            "min_amount_cents": cents("Lowest amount in cents (negative = outgoing), inclusive"),
            "max_amount_cents": cents("Highest amount in cents, inclusive"),
            "account_ids": {
                "type": "array", "items": { "type": "integer" }, "minItems": 1,
                "description": "Shared accounts the rule applies to (from list_accounts)"
            },
            "tags": {
                "type": "array", "items": { "type": "string" },
                "description": "Names of existing tags (list_tags) the rule adds"
            },
            "apply": {
                "type": "string", "enum": ["none", "uncategorized"],
                "description": "uncategorized: also categorise matching bookings without a category now (default none)"
            }
        },
        "required": ["name", "pattern", "account_ids"],
        "additionalProperties": false
    })
}

/// What went wrong, for `girocrab-mcp --check` and the app's connection test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No socket: the app is not running, locked, or the interface is off.
    Unreachable,
    NoKey,
    KeyRejected,
    Disabled,
    Locked,
    Busy,
    Other,
}

impl Problem {
    /// Exit code of `--check` for shells (0 = works, 2 = wrong arguments).
    pub fn exit_code(self) -> i32 {
        match self {
            Problem::Other => 1,
            Problem::Unreachable => 3,
            Problem::NoKey => 4,
            Problem::KeyRejected => 5,
            Problem::Disabled => 6,
            Problem::Locked => 7,
            Problem::Busy => 8,
        }
    }

    /// Name in `--check --json` (`"problem"`), what the app's settings pane reads.
    pub fn name(self) -> &'static str {
        match self {
            Problem::Unreachable => "unreachable",
            Problem::NoKey => "no_key",
            Problem::KeyRejected => "key_rejected",
            Problem::Disabled => "disabled",
            Problem::Locked => "locked",
            Problem::Busy => "busy",
            Problem::Other => "other",
        }
    }
}

/// A failed tool call, worded for the user; sent as a tool result with `isError`.
#[derive(Debug, PartialEq)]
pub struct ToolError {
    pub problem: Problem,
    pub message: String,
}

impl ToolError {
    fn new(problem: Problem, message: impl Into<String>) -> Self {
        Self {
            problem,
            message: message.into(),
        }
    }

    fn other(message: impl Into<String>) -> Self {
        Self::new(Problem::Other, message)
    }
}

const SETTINGS: &str = "Settings › Analysis, German: Einstellungen › Analyse";
const UNREADABLE: &str = "GiroCrab sent an unreadable answer";

/// The socket answer of a refused request, as something the user can act on.
fn api_error(code: &str, message: &str) -> ToolError {
    let (problem, text) = match code {
        "locked" => (
            Problem::Locked,
            "GiroCrab is locked. Unlock it to continue.".into(),
        ),
        "disabled" => (
            Problem::Disabled,
            format!("External analysis is turned off in GiroCrab ({SETTINGS})."),
        ),
        "unauthorized" => (
            Problem::KeyRejected,
            format!(
                "GiroCrab did not accept the access key. Create a new key in GiroCrab \
                 ({SETTINGS}) and update this program's configuration."
            ),
        ),
        "busy" => (
            Problem::Busy,
            "GiroCrab is busy with other programs. Try again shortly.".into(),
        ),
        "read_only" => (
            Problem::Other,
            format!(
                "Changing categories and tags is turned off in GiroCrab. The user can allow \
                 it there ({SETTINGS}, \"Allow changing categories and tags\")."
            ),
        ),
        _ => (Problem::Other, format!("{code}: {message}")),
    };
    ToolError::new(problem, text)
}

/// Why one exchange brought no answer.
enum NoAnswer {
    /// No pipe instance was available. Nothing was sent, so a retry is safe.
    #[cfg(windows)]
    Busy,
    /// Closed or reset before an answer line: worth another try.
    Retry,
    /// Told to the user as it is (cannot connect, timeout, unreadable answer).
    Fail(ToolError),
}

#[cfg(unix)]
fn connect_error(socket: &Path, e: io::Error) -> ToolError {
    let socket = socket.display();
    let (problem, text) = match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => (
            Problem::Unreachable,
            format!(
                "GiroCrab is not reachable: it is not running, the vault is locked, or \
                 external analysis is turned off ({SETTINGS}). Socket: {socket}"
            ),
        ),
        ErrorKind::PermissionDenied => (
            Problem::Other,
            format!(
                "GiroCrab's socket cannot be opened (permission denied): it belongs to \
                 another user, or --socket points to the wrong place. Socket: {socket}"
            ),
        ),
        // sun_path holds 104 bytes on macOS (108 on Linux).
        ErrorKind::InvalidInput => (
            Problem::Other,
            format!("The socket path is too long for a Unix socket: {socket}"),
        ),
        _ => (
            Problem::Other,
            format!("Cannot connect to GiroCrab ({socket}): {e}"),
        ),
    };
    ToolError::new(problem, text)
}

/// One request on a fresh connection: the protocol keeps no state on a
/// connection, and the app closes idle ones anyway. The answer is read even
/// when the write failed, because the app answers `busy` without reading.
#[cfg(unix)]
fn exchange(socket: &Path, line: &str) -> Result<Value, NoAnswer> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let stream =
        UnixStream::connect(socket).map_err(|e| NoAnswer::Fail(connect_error(socket, e)))?;
    // Fails (EINVAL on macOS) only on a connection the app already closed:
    // the read below then returns at once.
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let _ = (&stream).write_all(line.as_bytes());
    let mut answer = String::new();
    parse_answer(BufReader::new(&stream).read_line(&mut answer), &answer)
}

#[cfg(windows)]
fn exchange(socket: &Path, line: &str) -> Result<Value, NoAnswer> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let fail = |_| NoAnswer::Fail(ToolError::other("Cannot open or verify the local pipe."));
    if socket.as_os_str() != girocrab_pipe::name().map_err(fail)?.as_str() {
        return Err(NoAnswer::Fail(ToolError::other(
            "Only the local GiroCrab pipe for this user is allowed.",
        )));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(fail)?;
    runtime.block_on(async {
        // connect() verifies the server's SID before returning a writable pipe.
        let mut pipe = girocrab_pipe::connect().map_err(|e| match e.kind() {
            ErrorKind::WouldBlock => NoAnswer::Busy,
            ErrorKind::NotFound => NoAnswer::Fail(ToolError::new(
                Problem::Unreachable,
                format!("GiroCrab is not reachable. Unlock it and check {SETTINGS}."),
            )),
            _ => fail(e),
        })?;
        let mut answer = String::new();
        let read = tokio::time::timeout(IO_TIMEOUT, async {
            // A busy server can answer before reading the request.
            let _ = pipe.write_all(line.as_bytes()).await;
            BufReader::new(pipe).read_line(&mut answer).await
        })
        .await
        .unwrap_or_else(|_| Err(ErrorKind::TimedOut.into()));
        parse_answer(read, &answer)
    })
}

#[cfg(all(test, windows))]
#[test]
fn rejects_a_different_pipe_before_connecting() {
    let mut adapter = Adapter::new(Config {
        socket: PathBuf::from(r"\\.\pipe\unexpected"),
        token: Ok("gcapi_test".into()),
    });
    let err = adapter.check().unwrap_err();
    assert_eq!(err.problem, Problem::Other);
    assert!(err.message.contains("Only the local GiroCrab pipe"));
}

fn parse_answer(read: io::Result<usize>, answer: &str) -> Result<Value, NoAnswer> {
    let fail = |text: String| NoAnswer::Fail(ToolError::other(text));
    match read {
        Ok(n) if n > 0 => {
            serde_json::from_str(answer).map_err(|e| fail(format!("{UNREADABLE}: {e}")))
        }
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            Err(fail(format!(
                "GiroCrab did not answer within {} seconds.",
                IO_TIMEOUT.as_secs()
            )))
        }
        // An answer that is not UTF-8 arrived; asking again would not help.
        Err(e) if e.kind() == ErrorKind::InvalidData => Err(fail(format!("{UNREADABLE}: {e}"))),
        // EOF or reset before an answer line.
        _ => Err(NoAnswer::Retry),
    }
}

pub struct Adapter {
    config: Config,
    /// Negotiated in `initialize`: results carry `structuredContent`.
    structured: bool,
}

impl Adapter {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            structured: true,
        }
    }

    /// Answers one JSON-RPC message; None for notifications and responses.
    pub fn handle(&mut self, msg: Value) -> Option<Value> {
        let Value::Object(mut msg) = msg else {
            // Batches were dropped from MCP in 2025-06-18.
            return Some(rpc_error(
                Value::Null,
                -32600,
                "expected one JSON-RPC object",
            ));
        };
        let id = msg.remove("id");
        let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) else {
            // A response (result or error) is never answered; we send no
            // requests, so it is dropped. Anything else is no valid message.
            if msg.contains_key("result") || msg.contains_key("error") {
                return None;
            }
            return id.map(|id| rpc_error(id, -32600, "invalid request"));
        };
        let id = id?; // notifications (initialized, cancelled, …) need no answer
        let params = msg.remove("params").unwrap_or(Value::Null);
        Some(match method.as_str() {
            "initialize" => {
                let (result, version) = initialize(&params);
                self.structured = version >= STRUCTURED_FROM;
                rpc_result(id, result)
            }
            "ping" => rpc_result(id, json!({})),
            "tools/list" => rpc_result(id, tools_list()),
            "tools/call" => match self.call_tool(params) {
                Ok(result) => rpc_result(id, result),
                Err((code, message)) => rpc_error(id, code, &message),
            },
            _ => rpc_error(id, -32601, &format!("method not found: {method}")),
        })
    }

    /// A tool result (also for refused requests); Err only for a call that
    /// names no known tool.
    fn call_tool(&mut self, params: Value) -> Result<Value, (i64, String)> {
        let Value::Object(mut params) = params else {
            return Err((-32602, "tools/call needs params".into()));
        };
        let name = params.get("name").and_then(Value::as_str).unwrap_or("");
        let tool = TOOLS
            .iter()
            .find(|t| t.name == name)
            .ok_or_else(|| (-32602, format!("unknown tool: {name}")))?;
        let arguments = match params.remove("arguments") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(a) => a,
        };
        Ok(match self.request(tool.method, arguments) {
            Ok(result) => {
                // Compact: the text block is what most clients hand to the model.
                let mut out = tool_result(result.to_string(), false);
                if self.structured {
                    // Lists are wrapped: structured content must be an object.
                    out["structuredContent"] = match result {
                        Value::Object(_) => result,
                        other => json!({ "items": other }),
                    };
                }
                out
            }
            Err(e) => tool_result(e.message, true),
        })
    }

    /// One request on the socket; `busy` and a dropped connection are tried
    /// again after a short wait.
    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, ToolError> {
        let token = self
            .config
            .token
            .clone()
            .map_err(|e| ToolError::new(Problem::NoKey, e))?;
        self.request_with(&token, method, params)
    }

    /// `--check`: the info call with the configured key. Without one, the app
    /// is still asked (with no key, which it always refuses), so the answer
    /// tells whether it is reachable.
    pub fn check(&mut self) -> Result<Value, ToolError> {
        let Err(missing) = &self.config.token else {
            return self.request("info", json!({}));
        };
        let reachable = format!("GiroCrab is reachable. {missing}");
        match self.request_with("", "info", json!({})) {
            Err(e) if e.problem == Problem::KeyRejected => {
                Err(ToolError::new(Problem::NoKey, reachable))
            }
            other => other,
        }
    }

    fn request_with(
        &mut self,
        token: &str,
        method: &str,
        params: Value,
    ) -> Result<Value, ToolError> {
        let mut line =
            json!({ "v": API_VERSION, "token": token, "method": method, "params": params })
                .to_string();
        line.push('\n');
        let mut retries = RETRIES;
        loop {
            let refused = match exchange(&self.config.socket, &line) {
                Ok(Value::Object(mut answer)) => match answer.remove("error") {
                    None => return Ok(answer.remove("result").unwrap_or(Value::Null)),
                    Some(err) => {
                        let code = err
                            .get("code")
                            .and_then(Value::as_str)
                            .unwrap_or("internal");
                        let message = err.get("message").and_then(Value::as_str).unwrap_or("");
                        let error = api_error(code, message);
                        if code != "busy" {
                            return Err(error);
                        }
                        error
                    }
                },
                Ok(_) => return Err(ToolError::other(format!("{UNREADABLE}."))),
                #[cfg(windows)]
                Err(NoAnswer::Busy) => api_error("busy", ""),
                Err(NoAnswer::Fail(e)) => return Err(e),
                // The app may have stored it before the connection closed: sending a
                // non-idempotent write again can duplicate or alter state (`busy` comes
                // before reading, so it may still retry).
                Err(NoAnswer::Retry) if creates(method) => {
                    return Err(ToolError::other(
                        "GiroCrab closed the connection without an answer; the rule may have \
                         been created. Check list_rules before trying again.",
                    ));
                }
                Err(NoAnswer::Retry) if cannot_replay_edit(method) => {
                    return Err(ToolError::other(
                        "GiroCrab closed the connection without an answer; the booking may \
                         already have been changed. Check list_transactions before trying again.",
                    ));
                }
                Err(NoAnswer::Retry) => {
                    ToolError::other("GiroCrab closed the connection without an answer.")
                }
            };
            if retries == 0 {
                return Err(refused);
            }
            retries -= 1;
            std::thread::sleep(RETRY_WAIT);
        }
    }
}

/// Whether the socket method adds something, so that sending it twice adds it twice.
fn creates(method: &str) -> bool {
    TOOLS
        .iter()
        .any(|t| t.method == method && t.access == Access::Create)
}

/// After a dropped pipe, only reads can be replayed. Keep the existing Unix
/// policy for idempotent edits.
fn cannot_replay_edit(method: &str) -> bool {
    TOOLS.iter().any(|t| {
        t.method == method
            && (t.access == Access::EditNonIdempotent
                || (cfg!(windows) && t.access == Access::Edit))
    })
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// The answer to `initialize` and the MCP revision it settles on.
fn initialize(params: &Value) -> (Value, &'static str) {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = PROTOCOL_VERSIONS
        .iter()
        .find(|v| Some(**v) == asked)
        .copied()
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    let result = json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "girocrab-mcp", "title": "GiroCrab", "version": env!("CARGO_PKG_VERSION") },
        "instructions": "Access to the accounts, account groups, bookings, categories, tags \
            and totals the user shares in GiroCrab. Reading only, except set_category, set_tags, set_splits and \
            create_rule, which work only while the user allows each kind of change; nothing else \
            can be changed, and nothing can be paid. Keep categories the user set by hand \
            (category_source manual) unless asked to change them. Amounts are in cents. If a tool \
            reports that GiroCrab is locked or not reachable, ask the user to unlock or start \
            GiroCrab."
    });
    (result, version)
}

fn tools_list() -> Value {
    let tools: Vec<Value> = TOOLS
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": (t.schema)(),
                "annotations": match t.access {
                    Access::Read => json!({ "readOnlyHint": true, "openWorldHint": false }),
                    Access::Edit => json!({ "readOnlyHint": false, "destructiveHint": true,
                                            "idempotentHint": true, "openWorldHint": false }),
                    Access::EditNonIdempotent => json!({ "readOnlyHint": false, "destructiveHint": true,
                                                         "idempotentHint": false, "openWorldHint": false }),
                    Access::Create => json!({ "readOnlyHint": false, "destructiveHint": false,
                                              "idempotentHint": false, "openWorldHint": false }),
                }
            })
        })
        .collect();
    json!({ "tools": tools })
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}
