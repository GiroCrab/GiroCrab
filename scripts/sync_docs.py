#!/usr/bin/env python3
"""Transforms behind scripts/sync-docs-and-website.sh (pure file edits, no git/network).

  sync_docs.py readme  <repo-root> --version vX.Y.Z   # README.md, docs/connectors.md, docs/assets/download-macos.svg
  sync_docs.py site    <repo-root> <site-dir> --version vX.Y.Z
  sync_docs.py notes   <repo-root>                   # only the notices in docs/*-connector.md

Only machine-derivable facts are rewritten; all prose stays untouched:
  * version strings (download button alt text / SVG, "Version vX", "Aktuelle Version", meta description)
  * the block between `<!-- sync:connectors:start -->` and `<!-- sync:connectors:end -->`
    in README.md (DE/EN): a short overview of the banks per interface with a link to docs/connectors.md;
    the block between `<!-- sync:connector-details:start -->` / `:end -->` in docs/connectors.md: the full
    bank & capability matrix derived from `BANK_MATRIX` in girocrab-core/src/connectors/catalog.rs
    (interface, capabilities, test status) plus the institute count of girocrab-core/data/fints_directory.tsv
  * the notice between `<!-- sync:connector-note:start -->` and `<!-- sync:connector-note:end -->`
    at the top of each docs/<key>-connector.md in CONNECTOR_DOCS (from the matrix fields `official`
    and `capabilities`: the notice, then a line with the capabilities of the row, plus those of
    EXTRA_CAPABILITY_ROWS for a page that covers more than one row, and CAPABILITY_NOTES for
    features available through a separate route).
  * website only: the block between `<!-- sync:news:start -->` and `<!-- sync:news:end -->`
    (section "Neu in vX"), built from the README section `### ✨ Neu in vX` of the synced version.
Idempotent: a second run changes nothing.
"""
import argparse
import html
import re
import sys
from pathlib import Path

VERSION_RE = re.compile(r"^v\d+\.\d+\.\d+$")

START, END = "<!-- sync:connectors:start -->", "<!-- sync:connectors:end -->"
# The website uses its own markers (the filter input sits above them, outside the generated part).
SITE_START, SITE_END = "<!-- BEGIN GENERATED BANKS TABLE -->", "<!-- END GENERATED BANKS TABLE -->"
NEWS_START, NEWS_END = "<!-- sync:news:start -->", "<!-- sync:news:end -->"
DETAILS_START, DETAILS_END = "<!-- sync:connector-details:start -->", "<!-- sync:connector-details:end -->"
DETAILS_PATH = "docs/connectors.md"
# Everything in docs/connectors.md outside the generated block.
DETAILS_STATIC = (
    "# Unterstützte Banken & Schnittstellen / Supported Banks & Interfaces\n\n"
    "Aus dem Konnektor-Katalog erzeugt (`scripts/sync_docs.py`), bitte nicht von Hand ändern – "
    "generated from the connector catalog, please do not edit by hand.\n\n"
)
REPO_URL = "https://github.com/GiroCrab/GiroCrab"


CAPS = ["Transactions", "Balances", "Securities", "SecurityTransactions", "Transfers", "StandingOrders", "Documents"]
INTERFACES = {
    "de": {
        "Fints": "FinTS 3.0",
        "RestApi": "Offizielle API",
        "EnableBanking": "PSD2 (Enable Banking)",
        "DirectPortal": "Direkt-API (inoffiziell)",
        "WebPortal": "Browser-Portal (inoffiziell)",
        "FileImport": "Datei-Import",
    },
    "en": {
        "Fints": "FinTS 3.0",
        "RestApi": "Official API",
        "EnableBanking": "PSD2 (Enable Banking)",
        "DirectPortal": "Direct API (unofficial)",
        "WebPortal": "Browser portal (unofficial)",
        "FileImport": "File import",
    },
}
GENERIC_ENTRIES = (
    "FinTS-Bank (BLZ + URL)",
    "Bank per PSD2 (Enable Banking)",
)
STATUSES = ["Verified", "TestingWanted", "Limited"]

# catalog.rs entry names -> display names per language (everything else is shown as is).
NAMES = {
    "de": {
        "FinTS-Bank (BLZ + URL)": "FinTS-Banken (BLZ + URL)",
        "Bank per PSD2 (Enable Banking)": "Weitere Banken per PSD2 (Enable Banking)",
    },
    "en": {
        "FinTS-Bank (BLZ + URL)": "FinTS banks (bank code + URL)",
        "Bank per PSD2 (Enable Banking)": "More banks via PSD2 (Enable Banking)",
        "Amazon Bestellungen": "Amazon orders",
        "Amazon Visa (Web-Portal)": "Amazon Visa (web portal)",
        "American Express (Web-Portal)": "American Express (web portal)",
        "C24 (Web-Banking, inoffiziell)": "C24 (Web-Banking, unofficial)",
        "Consorsbank (Online-Archiv, inoffiziell)": "Consorsbank (Online-Archiv, unofficial)",
        "norisbank (Postfach, inoffiziell)": "norisbank (post box, unofficial)",
        "ING (Post-Box, inoffiziell)": "ING (Post-Box, unofficial)",
    },
}

TEXT = {
    "de": {
        "heading": ["Bank", "Zugangsart", "Umsätze", "Salden", "Depot", "Depot-Aktivitäten", "Überweisung",
                    "Dauerauftrag", "PDF/Postfach", "Status"],
        "status": {"Verified": "✅ Verifiziert", "TestingWanted": "🧪 Test gesucht",
                   "Limited": "⚠️ Mit Einschränkungen"},
        "legend": ("✅ mit echten Konten getestet · 🧪 implementiert, Rückmeldungen aus der Praxis "
                   "willkommen (Issue verlinkt) · ⚠️ bekannte Einschränkungen · ✓ umgesetzt · "
                   "– nicht umgesetzt. Bei FinTS hängen Depot, Überweisung, Dauerauftrag und "
                   "PDF-Kontoauszüge vom Angebot der jeweiligen Bank ab. Depot: Positionen; "
                   "Depot-Aktivitäten: Käufe, Verkäufe und Ausschüttungen als eigene Einträge. "
                   "Anlageklasse und Instrument ermittelt GiroCrab für jedes Depot selbst, einige "
                   "Konnektoren übernehmen sie von der Bank."),
        "more": ("Weitere deutsche Banken mit FinTS 3.0 (PIN/TAN) lassen sich über BLZ und "
                 "FinTS-URL anbinden ({n} Institute im [FinTS-Verzeichnis]({fints_tsv}), u. a. "
                 "Sparkassen, Volksbanken/VR-Banken, DKB, Deutsche Bank, Postbank); europäische "
                 "PSD2-Banken über Enable Banking mit einer eigenen, kostenlosen Anwendung."),
        "title": "🇩🇪 Deutsch",
        "details": "Zugangsarten, Stärken/Einschränkungen und bankzentrierte Funktionsmatrix: [docs/connectors.md](docs/connectors.md).",
    },
    "en": {
        "heading": ["Bank", "Access type", "Transactions", "Balances", "Securities", "Securities activity", "Transfers",
                    "Standing orders", "PDF/post box", "Status"],
        "status": {"Verified": "✅ Verified", "TestingWanted": "🧪 Testing wanted",
                   "Limited": "⚠️ Limited"},
        "legend": ("✅ tested with real accounts · 🧪 implemented, feedback from real accounts "
                   "welcome (issue linked) · ⚠️ known limitations · ✓ implemented · – not "
                   "implemented. For FinTS, securities, transfers, standing orders and PDF statements "
                   "depend on what the individual bank offers. Securities: positions; securities "
                   "activity: buys, sells and distributions as entries of their own. GiroCrab works "
                   "out asset class and instrument for every depot itself; some connectors take them "
                   "over from the bank."),
        "more": ("Further German banks with FinTS 3.0 (PIN/TAN) can be connected via bank code "
                 "and FinTS URL ({n} institutions in the [FinTS directory]({fints_tsv}), e.g. "
                 "Sparkassen, Volksbanken, DKB, Deutsche Bank, Postbank); European PSD2 banks "
                 "via Enable Banking with your own free application."),
        "title": "🇬🇧 English",
        "details": "Access types, trade-offs and bank-centric feature matrix: [docs/connectors.md](docs/connectors.md).",
    },
}


def parse_matrix(text):
    """-> [dict(name, kind, interface, official, capabilities, status, issues)] from `BANK_MATRIX` in catalog.rs."""
    pat = re.compile(
        r'MatrixEntry\s*\{\s*name:\s*"([^"]+)",\s*kind:\s*(?:Some\(ConnectorKind::(\w+)\)|None),\s*'
        r"interface:\s*Interface::(\w+),\s*(?://[^\n]*\s*)?official:\s*(Some\((?:true|false)\)|None),\s*capabilities:\s*&\[([^\]]*)\],\s*"
        r"status:\s*Status::(\w+),\s*issues:\s*&\[([^\]]*)\],?\s*\}"
    )
    out = []
    for name, kind, iface, official, caps, status, issues in pat.findall(text):
        caps = re.findall(r"Capability::(\w+)", caps)
        if iface not in INTERFACES["de"] or status not in STATUSES or not set(caps) <= set(CAPS):
            sys.exit(f"error: unknown interface/status/capability in catalog.rs entry {name!r}")
        out.append({"name": name, "kind": kind or None, "interface": iface, "capabilities": caps,
                    "official": None if official == "None" else official == "Some(true)", "status": status,
                    "issues": [int(i) for i in re.findall(r"\d+", issues)]})
    return out


NOTE_START, NOTE_END = "<!-- sync:connector-note:start -->", "<!-- sync:connector-note:end -->"
# docs/<key>-connector.md -> (BANK_MATRIX name, name shown in the notice).
# Sorted by key; test_sync_docs.py checks this and the real docs/ and catalog.rs.
CONNECTOR_DOCS = {
    "advanzia": ("Advanzia Bank", "Advanzia Bank"),
    "airplus": ("AirPlus Corporate Card", "AirPlus"),
    "alte-leipziger": ("Alte Leipziger (Bausparen)", "Alte Leipziger"),
    "amazon-visa": ("Amazon Visa", "Amazon Visa"),
    "axashareplan": ("AXA Mitarbeiter Shareplan", "AXA"),
    "ayvens-bank": ("Ayvens Bank", "Ayvens Bank"),
    "berghauscie": ("Berghaus & Cie (Weindepot)", "Berghaus & Cie"),
    "bitcoin-core": ("Bitcoin Core", "Bitcoin Core"),
    "bitpanda": ("Bitpanda", "Bitpanda"),
    "bwbank": ("BW-Bank Kreditkarte (Kartenservice online)", "BW-Bank"),
    "commerzbank-firmenkarten": ("Commerzbank Firmenkartenportal (Business/Corporate Card)", "Commerzbank"),
    "consorsbank": ("Consorsbank", "Consorsbank"),
    "dab": ("DAB BNP Paribas", "DAB BNP Paribas"),
    "easybank": ("easybank (ehem. Barclays)", "easybank"),
    "equateplus": ("EquatePlus", "EquatePlus"),
    "ethereum": ("Ethereum-Adressen", "Ethereum"),
    "flatex": ("flatex (flatexDEGIRO Bank)", "flatexDEGIRO Bank"),
    "fnz": ("FNZ Bank", "FNZ Bank"),
    "goandgrow": ("Go & Grow", "Go & Grow"),
    "kontist": ("Kontist", "Kontist"),
    "lbs-sued": ("LBS Süd (Bausparen)", "LBS Süd"),
    "miles-and-more": ("Miles & More Kreditkarte (Deutsche Bank)", "Deutsche Bank / Miles & More"),
    "monefit": ("Monefit SmartSaver", "Monefit"),
    "quirion": ("quirion", "quirion"),
    "raisin": ("Raisin / WeltSparen", "Raisin"),
    "scalable-capital": ("Scalable Capital", "Scalable Capital"),
    "schwaebisch-hall": ("Schwäbisch Hall (Bausparen)", "Schwäbisch Hall"),
    "sharinbox": ("Sharinbox (Société Générale)", "Société Générale"),
    "trade-republic": ("Trade Republic", "Trade Republic"),
    "uberspace": ("Uberspace", "Uberspace"),
    "unioninvestment": ("Union Investment", "Union Investment"),
    "volkswagen-bank": ("Volkswagen Bank", "Volkswagen Bank"),
}


# A page that documents more than its own row: their capabilities are shown together.
# Consorsbank: FinTS (transactions, balances, securities) plus the Online-Archiv for PDFs.
EXTRA_CAPABILITY_ROWS = {
    "consorsbank": ("Consorsbank (Online-Archiv, inoffiziell)",),
}

# Additional capabilities outside the catalog row's regular fetch, in German and English.
CAPABILITY_NOTES = {
    "amazon-visa": (
        "Die Übersicht gilt für Enable Banking (PSD2). Das Kundenportal ruft PDF-Kontoauszüge ab.",
        "This summary covers Enable Banking (PSD2). The customer portal fetches PDF statements.",
    ),
    "equateplus": (
        "PDFs lassen sich separat über **Dokumente laden …** abrufen.",
        "PDFs can be fetched on demand using **Load documents …**.",
    ),
}

# Extra doc links for matrix rows that share or use a non-*-connector.md doc (filename inside docs/).
EXTRA_DOC_LINKS = {
    "Amazon Visa (Web-Portal)": "amazon-visa-connector.md",
    "ING (Post-Box, inoffiziell)": "ing-postbox.md",
    "norisbank": "norisbank-postfach.md",
    "norisbank (Postfach, inoffiziell)": "norisbank-postfach.md",
}

# BANK_MATRIX row name -> filename inside docs/ that documents it.
DOC_BY_ROW = {
    **{row: f"{key}-connector.md" for key, rows in CONNECTOR_DOCS.items()
       for row in (rows[0], *EXTRA_CAPABILITY_ROWS.get(key, ()))},
    **EXTRA_DOC_LINKS,
}



def doc_capabilities(key, by_name):
    """Capabilities shown on docs/<key>-connector.md: its row's, plus those of EXTRA_CAPABILITY_ROWS."""
    rows = (CONNECTOR_DOCS[key][0], *EXTRA_CAPABILITY_ROWS.get(key, ()))
    return {cap for row in rows for cap in by_name[row]["capabilities"]}


def capability_line(lang, capabilities):
    """The capability columns of the docs/connectors.md table, in its order and wording."""
    marks = ("✓" if cap in capabilities else "–" for cap in CAPS)
    return " · ".join(f"{label} {mark}" for label, mark in zip(TEXT[lang]["heading"][2:-1], marks))


def connector_note(bank, official, capabilities, *, key=None):
    """Notice block for the top of a connector doc, from the matrix fields `official` and `capabilities`."""
    de = {True: "offiziell", False: "inoffiziell", None: "noch zu klären"}[official]
    en = {True: "official", False: "unofficial", None: "to be confirmed"}[official]
    de_note, en_note = CAPABILITY_NOTES.get(key, ("", ""))
    extra = f">\n> {de_note}\n> {en_note}\n" if de_note else ""
    return (
        f"{NOTE_START}\n"
        f"> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner "
        f"Verbindung zum Anbieter {bank}. Schnittstelle: {de}. Bei inoffiziellen Schnittstellen kann die Nutzung gegen "
        f"die Nutzungsbedingungen des Anbieters verstoßen.\n"
        f"> This connector is an independent community project and is not affiliated with {bank}. "
        f"Interface: {en}. Using unofficial interfaces may violate the provider's terms of service.\n"
        f">\n"
        f"> **Funktionen / Features:** {capability_line('de', capabilities)}\n"
        f"> Features: {capability_line('en', capabilities)}\n"
        f"{extra}"
        f"{NOTE_END}"
    )


def replace_connector_note(text, note):
    pat = re.compile(re.escape(NOTE_START) + r".*?" + re.escape(NOTE_END), re.S)
    if pat.search(text):
        return pat.sub(lambda m: note, text)
    nl = text.index("\n") + 1  # after the title line
    return text[:nl] + "\n" + note + "\n" + text[nl:]


def fints_count(tsv_text):
    return sum(1 for l in tsv_text.splitlines() if l.strip() and not l.startswith("#"))


def _bank_name(lang, e, fmt, doc_base):
    """Displayed bank name, linked to its connector page when it has one; `doc_base` is the path prefix."""
    name = NAMES[lang].get(e["name"], e["name"])
    key = DOC_BY_ROW.get(e["name"])
    if fmt == "html":
        name = html.escape(name)
        return f'<a href="{REPO_URL}/blob/main/docs/{key}">{name}</a>' if key else name
    return f"[{name}]({doc_base}{key})" if key else name


def _cells(lang, e, fmt, doc_base="docs/"):
    t = TEXT[lang]
    status = t["status"][e["status"]]
    for i in e["issues"]:
        link = f"{REPO_URL}/issues/{i}"
        status += f' <a href="{link}">#{i}</a>' if fmt == "html" else f" [#{i}]({link})"
    caps = ["✓" if c in e["capabilities"] else "–" for c in CAPS]
    esc = html.escape if fmt == "html" else (lambda s: s)
    return [_bank_name(lang, e, fmt, doc_base), esc(INTERFACES[lang][e["interface"]])] + caps + [status]


def _sorted(lang, matrix):
    """Keep the catalog's interface groups, alphabetize their displayed names (used for README overview)."""
    groups = {interface: i for i, interface in enumerate(dict.fromkeys(e["interface"] for e in matrix))}
    return sorted(matrix, key=lambda e: (
        groups[e["interface"]], NAMES[lang].get(e["name"], e["name"]).casefold()))


def _sorted_bank_centric(lang, matrix):
    """Generic FinTS/PSD2 rows pinned at top, then all banks alphabetically by displayed name."""
    def key(e):
        if e["name"] in GENERIC_ENTRIES:
            return (0, GENERIC_ENTRIES.index(e["name"]), "")
        return (1, 0, NAMES[lang].get(e["name"], e["name"]).casefold())

    return sorted(matrix, key=key)


def _count(n_fints, lang):
    return f"{n_fints:,}" if lang == "en" else f"{n_fints:,}".replace(",", ".")


def _more_html(more_md):
    parts = []
    pos = 0
    for m in re.finditer(r"\[([^\]]+)\]\((girocrab-core/[^)]+)\)", more_md):
        parts.append(html.escape(more_md[pos:m.start()]))
        label, target = html.escape(m.group(1)), html.escape(m.group(2), quote=True)
        parts.append(f'<a href="{REPO_URL}/blob/main/{target}">{label}</a>')
        pos = m.end()
    parts.append(html.escape(more_md[pos:]))
    return "".join(parts)


def matrix_text(lang, matrix, n_fints, fmt="md"):
    """Bank-centric matrix + note for one marker block. fmt: 'md' (docs/connectors.md) or 'html' (website, no inline JS/CSS)."""
    matrix = _sorted_bank_centric(lang, matrix)
    t = TEXT[lang]
    fints_tsv = "../girocrab-core/data/fints_directory.tsv" if fmt == "md" else "girocrab-core/data/fints_directory.tsv"
    more, legend = t["more"].format(n=_count(n_fints, lang), fints_tsv=fints_tsv), t["legend"]
    if fmt == "md":
        rows = ["| " + " | ".join(t["heading"]) + " |", "|" + "---|" * len(t["heading"])]
        rows += ["| " + " | ".join(_cells(lang, e, fmt, "")) + " |" for e in matrix]
        return "\n".join(rows) + f"\n\n{more}\n\n{legend}"
    head = "".join(f'<th scope="col">{html.escape(h)}</th>' for h in t["heading"])
    body = "".join(
        f'<tr class="status-{e["status"].lower()}">'
        + "".join(f"<td>{c}</td>" for c in _cells(lang, e, fmt)) + "</tr>"
        for e in matrix)
    return (f'<div class="matrix-wrap"><table class="bank-matrix"><thead><tr>{head}</tr></thead>'
            f"<tbody>{body}</tbody></table></div>"
            f'<p class="matrix-note">{_more_html(more)}</p>'
            f'<p class="matrix-note"><small>{html.escape(legend)}</small></p>')


def overview_text(lang, matrix, n_fints):
    """README overview: the banks per interface group, the FinTS/PSD2 note, a link to docs/connectors.md."""
    lines = []
    for e in _sorted(lang, matrix):
        if not lines or lines[-1][0] != e["interface"]:
            lines.append((e["interface"], []))
        lines[-1][1].append(_bank_name(lang, e, "md", "docs/"))
    paragraphs = [f"**{INTERFACES[lang][iface]}:** " + ", ".join(names) for iface, names in lines]
    paragraphs.append(TEXT[lang]["more"].format(n=_count(n_fints, lang), fints_tsv="girocrab-core/data/fints_directory.tsv"))
    paragraphs.append(TEXT[lang]["details"])
    return "\n\n".join(paragraphs)


def details_text(matrix, n_fints):
    """Content of the generated block in docs/connectors.md: the full matrix in German and English."""
    return "\n\n".join(
        f"## {TEXT[lang]['title']}\n\n" + matrix_text(lang, matrix, n_fints) for lang in ("de", "en"))


def replace_block(text, new_inner, start=START, end=END):
    """Replace the content of every marker block; keeps the markers. Returns (text, n_blocks)."""
    pat = re.compile(re.escape(start) + r".*?" + re.escape(end), re.S)
    return pat.subn(lambda m: f"{start}{new_inner(m)}{end}", text)


def replace_version(text, version):
    """Version strings only; patterns are specific so prose is never touched."""
    subs = [
        (r"v\d+\.\d+\.\d+( · Apple Silicon)", rf"{version}\1"),
        (r"(✓ Version )v\d+\.\d+\.\d+", rf"\g<1>{version}"),
        (r"(Aktuelle Version: \*\*)v\d+\.\d+\.\d+(\*\*)", rf"\g<1>{version}\2"),
        (r"(Current version: \*\*)v\d+\.\d+\.\d+(\*\*)", rf"\g<1>{version}\2"),
        (r"(GiroCrab )v\d+\.\d+\.\d+( ist die freie)", rf"\g<1>{version}\2"),
    ]
    for pat, rep in subs:
        text = re.sub(pat, rep, text)
    return text


# Issue references such as " (#1662)", " (`#1992`)" or " (#2084, #2364)": noise on the website.
ISSUE_REFS = re.compile(r"\s*\((?:`?#\d+`?(?:,\s*)?)+\)")


def inline_html(md):
    """The inline Markdown the README notes use (bold, italics, code) as escaped HTML."""
    out = html.escape(ISSUE_REFS.sub("", md).strip(), quote=False)
    out = re.sub(r"`([^`]+)`", r"<code>\1</code>", out)
    out = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", out)
    return re.sub(r"(?<![*\w])\*([^*]+)\*(?![*\w])", r"<em>\1</em>", out)


def news_html(readme, version):
    """Cards for the website section "Neu in vX" from README `### ✨ Neu in vX`; None if missing."""
    m = re.search(rf"^### ✨ Neu in {re.escape(version)}\n(.*?)(?=^#{{1,3}} |\Z)", readme, re.S | re.M)
    # A bullet with its indented continuation lines, joined into one line.
    bullets = [" ".join(b.split()) for b in re.findall(r"^- (.+(?:\n[ \t]+\S.*)*)", m.group(1), re.M)] if m else []
    if not bullets:
        return None
    cards = []
    for b in bullets:
        head = re.match(r"(.*?)\*\*(.+?):\*\*\s*(.*)", b)
        if head:
            title, text = inline_html(head.group(1) + head.group(2)), inline_html(head.group(3))
            cards.append(f'<div class="card"><h3>{title}</h3><p>{text}</p></div>')
        else:
            cards.append(f'<div class="card"><p>{inline_html(b)}</p></div>')
    return f"\n<h2>Neu in {version}</h2>\n<div class=\"grid\">\n" + "\n".join(cards) + "\n</div>\n"


def read_facts(root):
    matrix = parse_matrix((root / "girocrab-core/src/connectors/catalog.rs").read_text(encoding="utf-8"))
    if not matrix:
        sys.exit("error: no BANK_MATRIX entries parsed from catalog.rs (format changed?)")
    n = fints_count((root / "girocrab-core/data/fints_directory.tsv").read_text(encoding="utf-8"))
    return matrix, n


def edit(path, fn):
    old = path.read_text(encoding="utf-8")
    new = fn(old)
    if new != old:
        path.write_text(new, encoding="utf-8")
        print(f"updated {path}")
    return new != old


def run_readme(root, version):
    matrix, n = read_facts(root)

    def fix(text):
        text = replace_version(text, version)
        # Two blocks in README order: DE first, EN second.
        langs = iter(["de", "en"])
        text, k = replace_block(text, lambda m: f"\n{overview_text(next(langs, 'en'), matrix, n)}\n")
        if k != 2:
            sys.exit(f"error: README.md needs exactly 2 sync:connectors blocks (DE, EN), found {k}")
        return text

    # Created on the first run; later runs only replace its generated block.
    # Validate the existing markers before updating either file.
    path, inner = root / DETAILS_PATH, f"\n{details_text(matrix, n)}\n"
    old_details = path.read_text(encoding="utf-8") if path.exists() else None
    if old_details is None:
        new_details = DETAILS_STATIC + DETAILS_START + inner + DETAILS_END + "\n"
    else:
        new_details, k = replace_block(old_details, lambda m: inner, DETAILS_START, DETAILS_END)
        if k != 1 or old_details.count(DETAILS_START) != 1 or old_details.count(DETAILS_END) != 1:
            sys.exit(f"error: {DETAILS_PATH} needs exactly 1 complete sync:connector-details block")

    edit(root / "README.md", fix)
    if new_details != old_details:
        path.write_text(new_details, encoding="utf-8")
        print(f"updated {path}")
    edit(root / "docs/assets/download-macos.svg", lambda t: replace_version(t, version))
    run_notes(root, matrix)


def run_notes(root, matrix):
    by_name = {e["name"]: e for e in matrix}
    for key, (entry, shown) in CONNECTOR_DOCS.items():
        if not (root / f"docs/{key}-connector.md").exists():
            continue
        if entry not in by_name:
            sys.exit(f"error: {entry!r} not in BANK_MATRIX (docs/{key}-connector.md)")
        note = connector_note(shown, by_name[entry]["official"], doc_capabilities(key, by_name), key=key)
        edit(root / f"docs/{key}-connector.md", lambda t, note=note: replace_connector_note(t, note))


def run_site(root, site, version):
    matrix, n = read_facts(root)
    news = news_html((root / "README.md").read_text(encoding="utf-8"), version)
    if news is None:
        print(f"warning: README.md has no '### ✨ Neu in {version}' bullets – website section 'Neu in' unchanged",
              file=sys.stderr)

    def fix(text):
        text = replace_version(text, version)
        text, k = replace_block(text, lambda m: f"\n{matrix_text('de', matrix, n, 'html')}\n",
                                SITE_START, SITE_END)
        if k < 1:
            sys.exit("error: index.html has no BEGIN/END GENERATED BANKS TABLE block")
        if news is not None:
            text, k = replace_block(text, lambda m: news, NEWS_START, NEWS_END)
            if k != 1:
                sys.exit(f"error: index.html needs exactly 1 sync:news block, found {k}")
        return text

    edit(site / "index.html", fix)
    edit(site / "img/download-macos.svg", lambda t: replace_version(t, version))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["readme", "site", "notes"])
    ap.add_argument("root", type=Path)
    ap.add_argument("site", type=Path, nargs="?")
    ap.add_argument("--version")
    a = ap.parse_args()
    if a.mode == "notes":
        run_notes(a.root, read_facts(a.root)[0])
    elif not VERSION_RE.match(a.version or ""):
        sys.exit(f"error: version must look like v1.2.3, got {a.version!r}")
    elif a.mode == "readme":
        run_readme(a.root, a.version)
    else:
        if not a.site:
            sys.exit("error: site mode needs <site-dir>")
        run_site(a.root, a.site, a.version)


if __name__ == "__main__":
    main()
