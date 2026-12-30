#if os(macOS)
import SwiftUI
import WebKit
import Security
import Combine
import GiroCrabCore

enum DABLogin {
    // Style the bank's own controls in place. No image, input data or markup crosses the bridge.
    static let compactScript = #"""
    (() => {
      if (window.top !== window || location.origin !== "https://b2b.dab-bank.de" ||
          !location.pathname.startsWith("/Tradingcenter/")) return false;
      const previous = globalThis.gcSecureLayout;
      const restore = () => {
        previous?.remove();
        delete globalThis.gcSecureLayout;
        return false;
      };
      if (!compact || document.readyState !== "complete" || globalThis.gcSecureLayoutInvalidated) return restore();
      const shown = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
      const codes = Array.from(document.querySelectorAll("img#strongLogin_confirm_def_auth_securePlusCodeImage"))
        .filter(el => shown(el) && el.complete && el.naturalWidth > 0);
      if (codes.length !== 1) return restore();
      const warning = '[role=alert], [aria-invalid=true], .error, .errorMessage, .warning, [role=dialog]';
      // An alert role can also be the bank's ordinary SecurePlus instructions.
      // Keep those notices in the bank view. Only report fixed local codes to Swift.
      const messages = Array.from(document.querySelectorAll(warning)).filter(shown);
      const invalid = el => el.getAttribute("aria-invalid") === "true";
      const riskNotice = text => (text || "").split(/[.!?\n]+/).some(line =>
        !/^\s*(?:wenn|falls|sollte|sofern|was tun|hilfe bei)\b/i.test(line) &&
        /Sicherheitswarnung|(?:ungewöhnlich|verdächtig|unbekannt)\w*\s+(?:Anmeldung|Aktivität|Zugriff|Gerät)|(?:Anmeldung|Zugriff)\s+(?:war|ist)\s+(?:ungewöhnlich|verdächtig)/i.test(line));
      // Never compact a payment or order approval into a login prompt.
      const transactionContext = text => /(?:Auftrag|Order|Überweisung|Zahlung|Transaktion|Wertpapierauftrag|Lastschrift)\s+(?:(?:jetzt|hiermit)\s+)?(?:freigeben|bestätigen|autorisieren)|(?:Zahlung|Überweisung|Auftrag|Order)\s*(?:freigabe|bestätigung)|(?:Zahlungsbetrag|Zahlungsempfänger|Empfänger-IBAN|Ordervolumen)/i.test(text || "");
      const problem = text => (text || "").split(/[.!?\n]+/).some(line => {
        if (transactionContext(line) || /Fehlversuch|Zugang gesperrt/i.test(line)) return true;
        if (/^\s*(?:wenn|falls|sollte|sofern|was tun|hilfe bei)\b/i.test(line)) return false;
        if (riskNotice(line)) return true;
        return /(?:\bTAN\b|SecurePlusTAN|QR[ -]?Code|Sitzung|Anmeldung|Freigabe|Login|Gültigkeitsdauer|Zeitlimit|Zugang)[^.!?]{0,55}\b(?:ungültig|abgelaufen|fehlgeschlagen|falsch|inkorrekt|gesperrt|nicht (?:mehr )?(?:gültig|korrekt|erfolgreich))\b|(?:ungültige|falsche|abgelaufene) (?:TAN|Sitzung)|Fehler bei (?:der )?(?:Anmeldung|TAN-Eingabe)/i.test(line);
      });
      // The compact CSS can hide a newly inserted, unmarked warning.
      // Inspect its text even while the bank's full page is not visible.
      const hiddenWarning = () => {
        const text = document.body.textContent || document.body.innerText;
        return riskNotice(text) || transactionContext(text);
      };
      const critical = () => hiddenWarning() || messages.some(el => invalid(el) || problem(el.innerText));
      // Notice identity is not proof of unchanged, safe instructions.
      const noticeIssue = (el, code) => {
        if (!el.innerText?.trim() || el.contains(code)) return null;
        if (el.matches('[role=dialog]') || el.querySelector('input,button,select,textarea,[role=button]'))
          return "Q01b";
        if (!/Secure\s*Plus|QR[ -]?Code|\bTAN\b|Cookie/i.test(el.innerText) ||
            /\bFehler\b|gesperrt|Betrug|Warnung|Missbrauch|Phishing/i.test(el.innerText))
          return "Q01c";
        return null;
      };
      if (previous) {
        if (!previous.validSubmission()) {
          globalThis.gcSecureLayoutInvalidated = true;
          return restore();
        }
        if (previous.nodes[0] === codes[0] && previous.validNotices() &&
            previous.nodes.every(n => n.isConnected && shown(n))) return true;
        return restore();
      }
      const fail = code => { restore(); return code; };
      if (critical() || problem(document.body.innerText)) return fail("Q01a");
      const notices = messages.filter(el => el.innerText?.trim() && !el.contains(codes[0]));
      for (const el of notices) {
        const issue = noticeIssue(el, codes[0]);
        if (issue) return fail(issue);
      }
      const fields = Array.from(document.querySelectorAll("input")).filter(el =>
        shown(el) && !el.disabled && !el.readOnly && ["text","password","tel","number"].includes(el.type));
      const candidates = fields.filter(el => {
        const description = [el.name,el.id,el.placeholder,el.autocomplete,el.getAttribute("aria-label"),
          ...Array.from(el.labels || [], l=>l.textContent)].join(" ");
        return /tan(?!d)|otp|one-time-code/i.test(description) ||
          (/strongLogin/i.test(description) && !/identifier|zugang|password/i.test(description)) ||
          (fields.length === 1 && /\bTAN\b/i.test(el.parentElement.innerText));
      });
      if (candidates.length !== 1) return fail("Q02");
      const field = candidates[0], form = field.form;
      if (!form || form.method.toLowerCase() !== "post" || (form.target && form.target !== "_self") ||
          fields.some(el => el !== field && el.form === form && el.type === "password")) return fail("Q03");
      // Unknown hidden data may describe a financial transaction. Allow only
      // known framework/session field names; never inspect hidden values.
      const hiddenFieldsSafe = () => Array.from(form.elements).every(el => {
        if (el.type !== "hidden") return true;
        const name = el.name || "";
        return /^(?:(?:javax|jakarta)\.faces\.(?:ViewState|ClientWindow)|_?csrf(?:Token)?|_?xsrf(?:Token)?|sessionId|jsessionid|conversationId)$/i.test(name) ||
          (!!name && (name === form.name || name === form.id));
      });
      if (!hiddenFieldsSafe()) return fail("Q03");
      const action = new URL(form.action, location.href);
      if (action.origin !== location.origin || !action.pathname.startsWith("/Tradingcenter/") ||
          action.username || action.password) return fail("Q03");
      const approvalLabel = el => (el.innerText?.trim() || el.alt || el.getAttribute("aria-label") || el.title ||
            (el.tagName === "INPUT" ? el.getAttribute("value") : "") || "").trim();
      const loginApproval = el => /^(?:(?:SecurePlus[- ]?)?TAN\s+)?(?:weiter|ok|log[ -]?in|anmelden|bestätigen|senden|absenden|prüfen|einloggen|abschicken|übernehmen|fortfahren|authentifizieren|zur anmeldung|anmeldung bestätigen|anmeldung abschließen)[\s›»>→❯❱▶]*$/i.test(approvalLabel(el));
      const buttons = Array.from(form.querySelectorAll("button,a,input[type=button],input[type=submit],input[type=image],[role=button]"))
        .filter(el => {
          if (!shown(el) || (el.target && el.target !== "_self") || el.hasAttribute("formaction") ||
              el.hasAttribute("formtarget") || el.hasAttribute("formmethod") ||
              (el.form && el.form !== form)) return false;
          return loginApproval(el);
        });
      if (buttons.length !== 1) return fail("Q04");
      const notes = notices.filter(el => !notices.some(parent => parent !== el && parent.contains(el)));
      const nodes = [codes[0],field,buttons[0],...notes];
      if (!form.contains(field) || !form.contains(buttons[0])) return false;
      const style = document.createElement("style");
      const marks = new Map();
      for (const [i,node] of nodes.entries()) {
        marks.set(node,"item"+i);
        for (let p=node.parentElement;p && p!==document.body;p=p.parentElement) marks.set(p,"path");
      }
      if (nodes.some((n,i)=>marks.get(n)!=="item"+i)) return false;
      const attr = "data-gc-secure";
      for (const [el,kind] of marks) el.setAttribute(attr,kind);
      document.body.setAttribute(attr,"root");
      style.textContent = `
        html:has(body[data-gc-secure=root]),body[data-gc-secure=root] {
          min-width:0!important;width:auto!important;height:auto!important;margin:0!important;
          overflow:auto!important;background:white!important;color:#16352e!important;
        }
        body[data-gc-secure=root] {display:flex!important;flex-direction:column!important;
          align-items:center!important;justify-content:center!important;min-height:100vh!important;
          padding:12px!important;box-sizing:border-box!important;gap:14px!important;font-size:0!important}
        [data-gc-secure=path] {display:contents!important;font-size:0!important}
        :is([data-gc-secure=root],[data-gc-secure=path]) > :not([data-gc-secure]) {display:none!important}
        :is([data-gc-secure=root],[data-gc-secure=path])::before,
        :is([data-gc-secure=root],[data-gc-secure=path])::after {display:none!important}
        [data-gc-secure^=item] {position:static!important;float:none!important;margin:0!important;
          font:16px -apple-system,sans-serif!important;transform:none!important}
        [data-gc-secure^=item] {flex-shrink:0!important}
        [data-gc-secure^=item]:not([data-gc-secure=item0],[data-gc-secure=item1],[data-gc-secure=item2]) {
          order:0!important;max-width:95%!important;box-sizing:border-box!important;white-space:normal!important;
          height:auto!important;overflow:visible!important;font-size:13px!important}
        [data-gc-secure=item0] {order:1!important;width:clamp(170px,63vh,300px)!important;height:auto!important;max-width:90vw!important;object-fit:contain!important}
        [data-gc-secure=item1] {order:2!important;width:240px!important;height:40px!important;
          border:1px solid #889990!important;border-radius:8px!important;text-align:center!important;
          color:#162c27!important;background:white!important;letter-spacing:3px!important;font-size:20px!important}
        [data-gc-secure=item2] {order:3!important;min-height:32px!important;cursor:pointer!important}
      `;
      document.head.append(style);
      // Attribute changes can alter the already validated submission target.
      // Return to the unmodified bank page for the remainder of this document.
      const originalAction = form.action;
      const button = buttons[0];
      const validSubmission = () => form.isConnected && field.form === form && hiddenFieldsSafe() && loginApproval(button) &&
        form.action === originalAction && form.method.toLowerCase() === "post" &&
        (!form.target || form.target === "_self") && button.isConnected &&
        (!button.form || button.form === form) &&
        (!button.target || button.target === "_self") &&
        !["formaction","formtarget","formmethod"].some(name => button.hasAttribute(name));
      const invalidate = () => {
        globalThis.gcSecureLayoutInvalidated = true;
        remove();
        delete globalThis.gcSecureLayout;
      };
      const validNotices = () => {
        const current = Array.from(document.querySelectorAll(warning)).filter(shown);
        return !hiddenWarning() && current.every(el =>
          !invalid(el) && !problem(el.innerText) && !noticeIssue(el, codes[0]) &&
          (messages.includes(el) || !el.innerText?.trim()));
      };
      const beforeSubmit = event => {
        if (!validSubmission() || !validNotices() || (event.submitter && event.submitter !== button)) {
          event.preventDefault();
          event.stopImmediatePropagation();
          invalidate();
        }
      };
      const observer = new MutationObserver(changes => {
        // Form attributes are security-critical; other document changes
        // require fresh validation, including notices outside the form.
        if (changes.some(change => change.type === "attributes" &&
            (change.target === form || form.contains(change.target)))) {
          invalidate();
        } else if (changes.length) {
          remove();
          delete globalThis.gcSecureLayout;
        }
      });
      const remove = () => {
        observer.disconnect();
        form.removeEventListener("submit", beforeSubmit, true);
        button.removeEventListener("click", beforeSubmit, true);
        style.remove();
        document.body.removeAttribute(attr);
        for (const el of marks.keys()) el.removeAttribute(attr);
      };
      if (getComputedStyle(field).order !== "2" || !nodes.every(shown)) { remove(); return "Q05"; }
      form.addEventListener("submit", beforeSubmit, true);
      button.addEventListener("click", beforeSubmit, true);
      observer.observe(document.body, {childList:true,subtree:true,characterData:true,attributes:true,
        attributeFilter:["class","role","style","hidden","aria-hidden","aria-invalid"]});
      observer.observe(form, {childList:true,subtree:true,characterData:true,attributes:true});
      globalThis.gcSecureLayout = {nodes,remove,validSubmission,validNotices};
      return true;
    })()
    """#

    // In the isolated content world, fill only an unambiguous DAB login form.
    // Never return field contents and never submit a TAN or a second attempt.
    static let script = #"""
    (() => {
      if (location.origin !== "https://b2b.dab-bank.de" ||
          !/^\/Tradingcenter\//i.test(location.pathname) || window.top !== window) return "blocked";
      if (document.readyState !== "complete") return "loading";
      const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
      if (Array.from(document.querySelectorAll("img#strongLogin_confirm_def_auth_securePlusCodeImage")).some(visible)) return "challenge";
      if (document.querySelector('a[href*="securityLogoff"]')) return "signedIn";
      if (document.querySelector('input[autocomplete=one-time-code]')) return "challenge";
      const clean = s => (s || "").replace(/\s+/g," ").trim();
      const forms = Array.from(document.forms).filter(form => {
        const action = new URL(form.action, location.href);
        return form.method.toLowerCase() === "post" && action.origin === location.origin &&
          action.pathname.startsWith("/Tradingcenter/") && !action.username && !action.password &&
          (!form.target || form.target === "_self") &&
          /Zugangsnummer/i.test(form.innerText) && /Identifier/i.test(form.innerText);
      });
      if (!forms.length && /SecurePlus|QR.Code|TAN eingeben/i.test(document.body.innerText)) return "challenge";
      if (forms.length !== 1) return "form";
      const form = forms[0];
      const inputs = Array.from(form.querySelectorAll("input")).filter(el =>
        visible(el) && !el.disabled && !el.readOnly && ["text","tel","number","password"].includes(el.type));
      if (inputs.length !== 2 || inputs.some(el=>el.form !== form || /tan|otp/i.test(el.id+" "+el.name)))
        return "manual";
      const [user,secret] = inputs;
      // Require positive semantic evidence on both fields, not just DOM order.
      const label = el => [el.getAttribute("aria-label"),el.placeholder,el.name,el.id,
        ...Array.from(el.labels || [], l=>clean(l.textContent))].map(clean).join(" ");
      if (!/Zugangsnummer/i.test(label(user)) || !/Identifier/i.test(label(secret)) ||
          /Identifier/i.test(label(user)) || /Zugangsnummer/i.test(label(secret)) ||
          /(^|\s)(TAN|OTP)\b/i.test(label(user)+" "+label(secret)) ||
          form.innerText.search(/Zugangsnummer/i) > form.innerText.search(/Identifier/i)) return "manual";
      if (globalThis.dabLoginSent) return "pending";
      if (!submit) return "ready";
      if (!(user.value === '' && secret.value === '')) return "manual";
      const originalAction = form.action;
      // A unique login control may be disabled until input events enable it.
      // Do not expose credentials if the initial target is ambiguous.
      const loginLabel = text => /^(?:log[ -]?in|anmelden)(?: *[›»>→❯❱▶]+)?$/i.test(
        clean(text).replace(/[\u200B-\u200D\uFEFF]/g,""));
      const loginButtons = (requireEnabled) => Array.from(form.querySelectorAll("button,a,input[type=submit],input[type=image],input[type=button]"))
        .filter(el => {
          if (!visible(el) || (requireEnabled && (el.disabled || el.getAttribute("aria-disabled") === "true")) ||
              el.hasAttribute("formaction") || el.hasAttribute("formtarget") || el.hasAttribute("formmethod") ||
              (el.target && el.target !== "_self") || (el.form && el.form !== form)) return false;
          if (el.tagName === "A") {
            const href = clean(el.getAttribute("href"));
            if (!/^(?:#|javascript:\s*(?:void\s*\(0\))?\s*;?)$/i.test(href) &&
                !(href === "" && el.hasAttribute("onclick"))) return false;
          }
          const title = clean(el.innerText) || clean(el.textContent) ||
            (el.type === "button" || el.type === "submit" ? clean(el.getAttribute("value")) : "");
          return loginLabel(title || el.alt || el.getAttribute("aria-label") || el.title);
        });
      const priorButtons = loginButtons(false);
      if (priorButtons.length !== 1) return "click";
      user.value = access;
      secret.value = identifier;
      for (const field of inputs) {
        field.dispatchEvent(new Event("input",{bubbles:true}));
        field.dispatchEvent(new Event("change",{bubbles:true}));
      }
      const buttons = loginButtons(true);
      if (buttons.length !== 1 || buttons[0] !== priorButtons[0] || !form.isConnected || form.method.toLowerCase() !== "post" ||
          form.action !== originalAction || user.form !== form || secret.form !== form ||
          user.value !== access || secret.value !== identifier ||
          (form.target && form.target !== "_self")) {
        // Do not leave an unsent credential pair or a retry latch behind.
        for (const field of inputs) {
          field.value = "";
          field.dispatchEvent(new Event("input",{bubbles:true}));
          field.dispatchEvent(new Event("change",{bubbles:true}));
        }
        // A bank-side input handler may have changed a field again.
        for (const field of inputs) field.value = "";
        delete globalThis.dabLoginSent;
        return "click";
      }
      globalThis.dabLoginSent = true;
      buttons[0].click();
      return "sent";
    })()
    """#
}

enum DABTable {
    static func productRef(_ reference: String) -> String? {
        let parts = reference.split(separator: ":")
        guard let kind = parts.first, let number = parts.last,
              String(number).range(of: #"^[0-9]{6,16}$"#, options: .regularExpression) != nil,
              (kind == "depot" && parts.count == 2) ||
              (kind == "cash" && (parts.count == 2 || parts.count == 3)) else { return nil }
        return "\(kind):\(number)"
    }

    // Only a genuinely new access may bootstrap from a confirmed bank
    // session. Existing but pending/unrecognized choices prove no scope.
    static func knownProducts(_ choices: [ConnectionAccountChoice]) -> Set<String>? {
        guard !choices.isEmpty else { return nil }
        return Set(choices.filter { !$0.pending }.compactMap { productRef($0.accountRef) })
    }

    static func scopeAllows(_ known: Set<String>?, _ product: String, _ number: String) -> Bool {
        known?.contains("\(product):\(number)") ?? true
    }

    static func selectedProductRef(_ info: [String:Any]) -> String? {
        guard let number = info["number"] as? String else { return nil }
        let depot = info["depot"] as? [String:Any]
        let cash = info["cash"] as? [[String]]
        guard (depot != nil) != (cash != nil) else { return nil }
        if let depot {
            guard depot["positions"] is [[String]], depot["total"] is String else { return nil }
            return productRef("depot:\(number)")
        }
        if let cash, bookings(cash) != nil { return productRef("cash:\(number)") }
        return nil
    }

    static func depotMessage(_ code: String, _ data: [String:Any]) -> String {
        let hints = [
            "D01": String(localized: "Bitte das DAB-Tradingcenter öffnen."),
            "D02": String(localized: "Keine eindeutige Depottabelle. Bitte unter Depot die Depotübersicht öffnen."),
            "D03": String(localized: "Die Tabelle ist leer oder der Tabellenkopf weicht ab."),
            "D04": String(localized: "Gesamtsumme fehlt. Bitte Wertpapierart „Alle“ auswählen."),
            "D05": String(localized: "Die Gesamtsumme ist kein lesbarer EUR-Betrag."),
            "D06": String(localized: "Die Zeile hat zu wenige Spalten."),
            "D07": String(localized: "Bezeichnung oder WKN fehlt oder hat ein anderes Format."),
            "D08": String(localized: "Eine WKN erscheint mehrfach."),
            "D09": String(localized: "Erwartet werden Stück oder bei Anleihen ein EUR-Nominalbetrag und ein lesbarer EUR-Kurs."),
            "D10": String(localized: "Der EUR-Bestandswert ist nicht lesbar."),
            "D11": String(localized: "Summe außerhalb des unterstützten Bereichs."),
            "D12": String(localized: "Die Summe der Bestandswerte weicht vom Gesamtwert ab.")
        ]
        let line = (data["line"] as? Int).map { code == "D12" ? String(localized: " · \($0) Positionen") : String(localized: " · Zeile \($0)") } ?? ""
        return code + line + " · " + (hints[code] ?? String(localized: "Unbekanntes Tabellenformat."))
    }

    static let depotScript = #"""
    (() => {
        if (location.origin !== "https://b2b.dab-bank.de" ||
            !/^\/Tradingcenter\//i.test(location.pathname)) return {error:"D01"};
        function readDAB(root) {
          const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
          const tables = Array.from(root.querySelectorAll("table#depotOverviewTable")).filter(visible);
          if (tables.length !== 1) return {error:"D02"};
          const rows = Array.from(tables[0].rows).filter(r => r.cells?.length !== 0);
          const text = node => (node?.textContent || "").replace(/[\u200B-\u200D\uFEFF]/g,"").replace(/−/g,"-").replace(/\s+/g," ").trim();
          const values = (node, selector) => Array.from(node.querySelectorAll(selector), text);
          const number = /^[-+]?(?:\d{1,12}|\d{1,3}(?:\.\d{3}){1,3})(?:,\d{1,8})?$/;
          function cents(s) {
            if (!number.test(s) || !/,\d{2}$/.test(s)) return null;
            return Number(s.replace(/[.,]/g,""));
          }
          if (rows.length < 2 || rows.length > 5002 ||
              !rows[0].querySelector(".mdt_wert") || !rows[0].querySelector(".mdt_best")) return {error:"D03"};
          const footer = rows.pop();
          if (!footer.classList?.contains("saldo_btm") ||
              !/^Summe in Wertpapierart\s*\(Alle\)/i.test(text(footer.cells[0]))) return {error:"D04"};
          const total = values(footer,".betrag")[0] || "";
          if (!/ EUR$/.test(total)) return {error:"D05"};
          const target = cents(total.slice(0,-4));
          if (target === null) return {error:"D05"};
          const result = [], seen = new Set();
          let sum = 0;
          for (const row of rows.slice(1)) {
            const line = result.length + 1;
            if (row.cells.length < 4) return {error:"D06",line};
            const [stock,buy,quote,value] = row.cells;
            const name = text(stock.querySelector(".bestand_cols .link_pfeil")) || text(stock.querySelector(".bestand_cols a"));
            const [wkn,units] = values(stock,".bestand_cols .bez");
            const holding = (units || "").match(/^(.+?) (Stück|EUR)$/);
            const [costCurrency,date,kind] = values(buy,".inakt");
            const [entry,cost] = values(buy,".betrag");
            const currency = text(quote.querySelector(".inakt"));
            const price = text(quote.querySelector(".betrag strong")) || values(quote,".betrag")[0];
            const [amount,profit,percent] = values(value,".betrag");
            const amountCents = cents(amount || "");
            if (!name || name.length > 512 || !/^[A-Z0-9]{6}$/.test(wkn || "")) return {error:"D07",line};
            if (seen.has(wkn)) return {error:"D08",line};
            if (!holding || !number.test(holding[1])) return {error:"D09",line};
            const nominal = holding[2] === "EUR";
            if (nominal && (kind !== "Anleihe" || currency !== "EUR" || !number.test(price || ""))) return {error:"D09",line};
            const quantity = nominal ? units : holding[1];
            if (amountCents === null) return {error:"D10",line};
            // Optional columns are display-only. Missing values are never converted to zero.
            const display = s => s && s.length <= 512 ? s : "—";
            seen.add(wkn);
            sum += amountCents;
            if (!Number.isSafeInteger(sum)) return {error:"D11"};
            result.push([name,wkn,quantity,kind,date,entry,cost,costCurrency,price,currency,amount,profit,percent].map(display));
          }
          return sum === target ? {positions:result,total} : {error:"D12",line:result.length};
        }
        return readDAB(document);
    })()
    """#

    // Runs only in the isolated WebKit world. No credentials, form values or
    // session identifiers cross the bridge. Only the two overview links and
    // product choices in the matching DAB selector can be activated.
    static let batchScript = #"""
    (() => {
      const root = "/Tradingcenter/";
      if (location.origin !== "https://b2b.dab-bank.de" || !location.pathname.startsWith(root))
        return {state:"wait"};
      const paths = {cash:root+"Konto/Kontouebersicht/index.xhtml",depot:root+"Depot/Depotuebersicht/index.xhtml"};
      const path = paths[product];
      // The menu links to index.xhtml but JSF can redirect to the directory.
      // Compare only these exact aliases, never an arbitrary child route.
      const overview = value => value === path || value === path.slice(0,-"index.xhtml".length) || value === path.slice(0,-"/index.xhtml".length);
      if (!path || document.readyState !== "complete" ||
          !document.querySelector('a[href*="securityLogoff"]') ||
          document.querySelector('input[type=password],input[autocomplete=one-time-code]')) return {state:"wait",reason:"session"};
      // DAB can expose the logout link before the second factor is accepted.
      const challenge = /\bQR[\s-]*Code\b|\bTAN\b.{0,45}\b(eingeben|erzeugen|generieren|bestätigen)\b/i;
      const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
      if (Array.from(document.querySelectorAll("img#strongLogin_confirm_def_auth_securePlusCodeImage")).some(visible))
        return {state:"wait",reason:"challenge"};
      if ((mode === "login" || mode === "open" || mode === "reopen") && (challenge.test(document.body?.innerText || "") ||
          Array.from(document.querySelectorAll('input:not([type=hidden])')).some(field =>
            field.getClientRects().length && /(?:tan|otp)(?!d)|one.time.code/i.test(
              [field.id,field.name,field.placeholder,field.autocomplete].join(" ")))))
        return {state:"wait",reason:"challenge"};
      if (mode === "login") {
        const menu = Array.from(document.querySelectorAll("a[href]")).some(a =>
          a.origin === location.origin && overview(a.pathname) && a.search === "" && a.hash === "" &&
          (!a.target || a.target === "_self") && !a.hasAttribute("onclick") && !a.hasAttribute("download"));
        return menu || overview(location.pathname) ? {state:"signedIn"} : {state:"wait",reason:"menu"};
      }
      if (mode === "reopen" || !overview(location.pathname)) {
        if (mode !== "open" && mode !== "reopen") return {state:"wait",reason:"route"};
        const link = Array.from(document.querySelectorAll("a[href]")).find(a =>
          a.origin === location.origin && overview(a.pathname) && a.search === "" && a.hash === "" &&
          (!a.target || a.target === "_self") && !a.hasAttribute("onclick") && !a.hasAttribute("download"));
        if (!link) return {state:"link"};
        link.click();
        return {state:"moving"};
      }
      const depot = product === "depot";
      const selected = Array.from(document.querySelectorAll('a[id$=":selectedItem"]'))
        .filter(a=>visible(a) && (depot ? /secAccountNo:selectedItem$/i.test(a.id) :
          /(?:account|konto)/i.test(a.id) && !/secAccount/i.test(a.id)));
      if (selected.length !== 1) return {state:"selector"};
      const current = selected[0].textContent.replace(/\s+/g,"");
      const list = document.getElementById(selected[0].id.replace(/:selectedItem$/,":list"));
      if (!list || !/^\d{6,16}$/.test(current)) return {state:"selector"};
      const lines = Array.from(list.querySelectorAll(".header_dropdown_line"));
      const choices = lines.map(line=>{
        const anchor = line.querySelector("a");
        const number = anchor?.querySelector("._accountNumber")?.textContent.replace(/\s+/g,"");
        return {anchor,number};
      });
      const numbers = choices.map(item=>item.number);
      if (!numbers.includes(current) || numbers.length > 200 ||
          numbers.some(n=>!/^\d{6,16}$/.test(n || "")) || new Set(numbers).size !== numbers.length)
        return {state:"ambiguous"};
      const tables = depot ? Array.from(document.querySelectorAll("table#depotOverviewTable")).filter(visible) :
        Array.from(document.querySelectorAll("table")).filter(t=>visible(t) &&
          /^Saldo\s+per\s/i.test(t.rows[0]?.cells[0]?.innerText.trim() || ""));
      const table = tables.length === 1 ? tables[0] : null;
      if (mode === "select" && current !== wanted) {
        const a = choices.find(item=>item.number === wanted)?.anchor;
        if (!a || a.getAttribute("href") !== "#" || !/jsf\.ajax\.request/.test(a.getAttribute("onclick") || ""))
          return {state:"choice"};
        globalThis.dabOldRows = table ? Array.from(table.rows).slice(depot ? 1 : 2,-1) : [];
        // Even an empty inventory has a total: never reuse the previous depot's zero.
        if (table && !globalThis.dabOldRows.length)
          globalThis.dabOldRows = [depot ? table.rows[table.rows.length - 1] : table.rows[0]].filter(Boolean);
        a.click();
        return {state:"moving"};
      }
      if (wanted && current !== wanted) return {state:"wait",reason:"number"};
      if (globalThis.dabOldRows?.some(row=>row.isConnected)) return {state:"wait",reason:"rows"};
      if (!table) return {state:"empty",current,numbers};
      return {state:"ready",current,numbers};
    })()
    """#

    // Bound the action to the authenticated account overview and its period controls.
    static let periodScript = #"""
    (() => {
      if (location.origin !== "https://b2b.dab-bank.de" ||
          !/^\/Tradingcenter\/Konto\/Kontouebersicht(?:\/(?:index\.xhtml)?)?$/.test(location.pathname) ||
          !document.querySelector('a[href*="securityLogoff"]') ||
          document.querySelector('input[type=password],input[autocomplete=one-time-code]')) return "blocked";
      const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
      const selected = Array.from(document.querySelectorAll('a[id$=":selectedItem"]'))
        .filter(a=>visible(a) && /(?:account|konto)/i.test(a.id) && !/secAccount/i.test(a.id));
      if (selected.length !== 1 || selected[0].textContent.replace(/\s+/g,"") !== wanted) return "blocked";
      const rows = \#(DABTable.script);
      if (!rows || rows.length < 2) return "loading";
      const date = row => (row[0] || "").trim().match(/\d{2}\.\d{2}\.\d{4}$/)?.[0];
      if (date(rows[0]) === today && starts.includes(date(rows[rows.length-1]))) return "ready";
      if (mode === "poll") return "loading";
      const label = o => /^(?:der )?letzten? 30 tage$/i.test(o.textContent.replace(/\s+/g," ").trim());
      const options = Array.from(document.querySelectorAll("select")).filter(s=>visible(s) && !s.disabled)
        .flatMap(s=>Array.from(s.options).filter(o=>label(o) && !o.disabled).map(o=>[s,o]));
      if (options.length !== 1) return "filter";
      const [select,option] = options[0], form = select.form;
      if (!form) return "filter";
      let action;
      try { action = new URL(form.action, location.href); } catch { return "filter"; }
      if (form.method.toLowerCase() !== "post" || action.origin !== location.origin ||
          !/^\/Tradingcenter\/Konto\/Kontouebersicht(?:\/(?:index\.xhtml)?)?$/.test(action.pathname) ||
          action.username || action.password || (form.target && form.target !== "_self")) return "filter";
      const radios = Array.from(document.querySelectorAll('input[type="radio"]')).filter(r=>visible(r) && r.form === form);
      const preset = radios.filter(r=>r.compareDocumentPosition(select) & 4);
      if (mode === "set") {
        if (radios.length === 2 && preset.length === 1 && !preset[0].checked) {
          if (preset[0].disabled) return "filter";
          preset[0].click();
          return "radio";
        }
        select.selectedIndex = option.index;
        select.dispatchEvent(new Event("change",{bubbles:true}));
        return "changed";
      }
      if (!option.selected || (radios.length === 2 && preset.length === 1 && !preset[0].checked)) return "filter";
      const buttons = Array.from(document.querySelectorAll('a[id$="submitSearch"],a.ic_right,button[id$="submitSearch"],input[id$="submitSearch"]'))
        .filter(b=>visible(b) && b.closest("form") === form && !b.disabled && !b.target &&
          !["formaction","formtarget","formmethod"].some(name=>b.hasAttribute(name)) &&
          (b.id.endsWith("submitSearch") || /such/i.test(b.title || "") || /search/i.test(b.id)) &&
          (b.tagName === "A" ? b.getAttribute("href") === "#" : b.form === form));
      if (buttons.length !== 1) return "search";
      buttons[0].click();
      return "submitted";
    })()
    """#

    static func periodDates(_ now: Date) -> [String] {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/Berlin")!
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = calendar.timeZone
        format.dateFormat = "dd.MM.yyyy"
        return [0,-30,-29].compactMap { offset in
            calendar.date(byAdding: .day, value: offset, to: now).map { format.string(from: $0) }
        }
    }

    static func coversPeriod(_ rows: [[String]], _ dates: [String]) -> Bool {
        guard dates.count == 3, let first = rows.first?.first, let last = rows.last?.first,
              let end = first.split(whereSeparator: { $0.isWhitespace }).last,
              let start = last.split(whereSeparator: { $0.isWhitespace }).last else { return false }
        return String(end) == dates[0] && dates.dropFirst().contains(String(start))
    }

    static let snapshotScript = #"""
        (() => {
          if (location.origin !== "https://b2b.dab-bank.de" || !/^\/Tradingcenter\//i.test(location.pathname)) return null;
          const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
          const depotTables = Array.from(document.querySelectorAll("table#depotOverviewTable")).filter(visible);
          const cashTables = Array.from(document.querySelectorAll("table")).filter(t=>visible(t) &&
            /^Saldo\s+per\s/i.test(t.rows[0]?.cells?.[0]?.innerText?.trim() || ""));
          // A hidden table left by the bank's AJAX update proves no selection.
          if (depotTables.length + cashTables.length !== 1) return null;
          const depot = depotTables.length === 1;
          const selected = Array.from(document.querySelectorAll('a[id$=":selectedItem"]'))
            .filter(a => visible(a) && (depot ? /secAccountNo:selectedItem$/i.test(a.id) : /(?:account|konto)/i.test(a.id) && !/secAccount/i.test(a.id)));
          if (selected.length !== 1) return null;
          const number = selected[0].textContent.replace(/\s+/g,"");
          if (!/^\d{6,16}$/.test(number)) return null;
          if (depot) return {number, depot: \#(DABTable.depotScript)};
          return {number, cash: \#(DABTable.script)};
        })()
        """#
    static func allowed(_ url: URL?) -> Bool {
        guard let url else { return false }
        return url.scheme == "https" && url.host == "b2b.dab-bank.de"
            && (url.port == nil || url.port == 443) && url.user == nil && url.password == nil
    }

    // Keep multi-line cells intact. Never treat a balance as a transaction.
    static func cashCurrency(_ table: [[String]]) -> String? {
        guard table.count >= 2, let end = table.first, let start = table.last,
              end.count == 3, start.count == 3, (table.count == 2 || table[1].count == 5) else { return nil }
        let currency = end[2].trimmingCharacters(in: .whitespacesAndNewlines)
        guard currency.range(of: #"^[A-Z]{3}$"#, options: .regularExpression) != nil,
              Locale.Currency.isoCurrencies.contains(Locale.Currency(currency)),
              currency != "XXX", currency != "XTS",
              start[2].trimmingCharacters(in: .whitespacesAndNewlines) == currency,
              table.count == 2 || table[1][3].split(whereSeparator: { $0.isWhitespace }).joined(separator: " ") == "Betrag in " + currency
        else { return nil }
        return currency
    }

    // Only collapse an explicit empty-period message between the two balances.
    // Unknown rows or mismatched amounts must still fail reconciliation.
    static func cashTable(_ input: [[String]]) -> [[String]] {
        guard (2...4).contains(input.count), let end = input.first, let start = input.last,
              end.count == 3, start.count == 3 else { return input }
        var rows = Array(input.dropFirst().dropLast())
        let hasHeader = rows.first?.first?.contains("Buchungstag") == true
        if hasHeader { rows.removeFirst() }
        if let message = rows.first {
            let text = message.joined(separator: " ").split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
            guard rows.count == 1, text == "Keine Aufträge im ausgewählten Zeitraum vorhanden" || text.range(of: #"^(?:Für (?:den|diesen) (?:gewählten |ausgewählten )?Zeitraum (?:sind |liegen |wurden )?)?(?:Es (?:sind |liegen |wurden )?)?keine (?:gebuchten )?(?:Konto)?(?:umsätze|buchungen|bewegungen|einträge|daten)(?: (?:im|für den) (?:gewählten |ausgewählten )?Zeitraum)?(?: vorhanden| gefunden| vor| verfügbar)?[.!]?$"#, options: [.regularExpression,.caseInsensitive]) != nil else { return input }
        }
        return hasHeader ? [end,input[1],start] : [end,start]
    }

    static func bookings(_ input: [[String]]) -> [[String]]? {
        let table = cashTable(input)
        func flat(_ s: String) -> String {
            s.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
        }
        func cents(_ s: String) -> Int64? {
            let raw = flat(s).replacingOccurrences(of: "−", with: "-")
            guard raw.range(of: #"^[+-]? ?(?:[0-9]{1,12}|[0-9]{1,3}(?:\.[0-9]{3}){1,3}),[0-9]{2}$"#,
                            options: .regularExpression) != nil else { return nil }
            return Int64(raw.filter { "0123456789-".contains($0) })
        }
        guard (2...5003).contains(table.count), let end = table.first, let start = table.last,
              end.count == 3, start.count == 3,
              flat(end[0]).hasPrefix("Saldo per "), flat(start[0]).hasPrefix("Buchungssaldo per "),
              let currency = cashCurrency(table),
              let closing = cents(end[1]), var balance = cents(start[1]),
              table.count == 2 || table[1].map(flat) == ["Buchungstag Valuta", "Buchungstext Auftraggeber / Empfänger",
                                    "Verwendungszweck", "Betrag in " + currency, "Aktion"] else { return nil }
        var result: [[String]] = []
        for cells in table.dropFirst(2).dropLast() {
            guard cells.count == 5, let delta = cents(cells[3]) else { return nil }
            let dates = flat(cells[0]).components(separatedBy: " ")
            let lines = cells[1].components(separatedBy: .newlines).map(flat).filter { !$0.isEmpty }
            guard dates.count == 2, let kind = lines.first, cells.allSatisfy({ $0.count <= 8192 }) else { return nil }
            balance += delta
            result.append([dates[0], flat(cells[3]), flat(cells[2]), dates[1],
                           lines.dropFirst().joined(separator: " "), kind])
        }
        return balance == closing ? result : nil
    }

    static let script = #"""
    (() => {
      if (location.origin !== "https://b2b.dab-bank.de" ||
          !/^\/tradingcenter(?:\/|$)/i.test(location.pathname)) return null;
      const visible = e => e.getClientRects().length && getComputedStyle(e).visibility === "visible";
      const matches = [];
      for (const table of document.querySelectorAll("table")) {
        if (!visible(table) || table.rows.length > 5003) continue;
        const rows = Array.from(table.rows).filter(visible);
        if (!/^Saldo\s+per\s/i.test(rows[0]?.cells[0]?.innerText.trim() || "")) continue;
        if (matches.length) return null;
        matches.push(rows.map((row,index) => Array.from(row.cells, (cell,i) =>
          i === 4 && index !== 1 ? "" : cell.innerText.trim())));
      }
      return matches.length === 1 ? matches[0] : null;
    })()
    """#

    static func csv(_ rows: [[String]], currency: String) -> Data? {
        guard rows.count <= 5000 else { return nil }
        var result = "Buchungstag;Betrag;Verwendungszweck;Valuta;Name;Währung;Buchungstext\n"
        let format = DateFormatter()
        format.locale = Locale(identifier: "en_US_POSIX")
        format.timeZone = TimeZone(secondsFromGMT: 0)
        format.dateFormat = "dd.MM.yyyy"
        func valid(_ value: String) -> Bool {
            guard let date = format.date(from: value) else { return false }
            return format.string(from: date) == value
        }
        for row in rows {
            guard row.count == 6, valid(row[0]), row[3].isEmpty || valid(row[3]),
                  !row[2].isEmpty || !row[4].isEmpty || !row[5].isEmpty else { return nil }
            let raw = row[1].replacingOccurrences(of: "−", with: "-")
            guard raw.range(of: #"^[+-]? ?(?:[0-9]{1,12}|[0-9]{1,3}(?:\.[0-9]{3}){1,3}),[0-9]{2}$"#,
                            options: .regularExpression) != nil else { return nil }
            let amount = raw.filter { "0123456789,-".contains($0) }
            let fields = [row[0], amount, row[2], row[3], row[4], currency, row[5]]
            result += fields.map { "\"" + $0.replacingOccurrences(of: "\"", with: "\"\"") + "\"" }
                .joined(separator: ";") + "\n"
        }
        return Data(result.utf8)
    }
}

struct DABAccess: Codable, Sendable, Equatable {
    let access: String
    let identifier: String
    var requiresConfirmation: Bool? = nil
}

enum DABSecrets {
    private static let attemptLock = NSRecursiveLock()

    // Persist the interlock before sending. A crash, cancellation or failed
    // login must never allow an unattended retry on the next sync.
    static func reserveAttempt(_ value: DABAccess, _ profile: UUID, using client: AdvanziaKeychainClient = .system, whileMapped: () throws -> Bool = { true }) throws {
        attemptLock.lock()
        defer { attemptLock.unlock() }
        guard value.requiresConfirmation != true, try read(profile, using: client) == value else {
            throw Failure.unavailable
        }
        var blocked = value
        blocked.requiresConfirmation = true
        try save(blocked, profile, using: client, whileMapped: whileMapped)
    }

    private static func key(_ profile: UUID, _ protected: Bool) -> [String:Any] {
        [kSecClass as String:kSecClassGenericPassword,
         kSecAttrService as String:AppVariant.keychainService("org.girocrab.dab.login.v1"),
         kSecAttrAccount as String:profile.uuidString,
         kSecAttrSynchronizable as String:false,
         kSecUseDataProtectionKeychain as String:protected]
    }

    static func read(_ profile: UUID, using client: AdvanziaKeychainClient = .system) throws -> DABAccess? {
        for protected in [true,false] {
            var query = key(profile,protected)
            query[kSecReturnData as String] = true
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            let (status,data) = client.copy(query)
            if status == errSecSuccess, let data { return try JSONDecoder().decode(DABAccess.self,from:data) }
            if status != errSecItemNotFound && status != errSecMissingEntitlement { throw Failure.unavailable }
        }
        return nil
    }

    static func save(_ value: DABAccess, _ profile: UUID, using client: AdvanziaKeychainClient = .system, whileMapped: () throws -> Bool = { true }) throws {
        attemptLock.lock()
        defer { attemptLock.unlock() }
        // A deletion before the check prevents the save; a deletion after
        // the check queues cleanup, which must acquire the same lock.
        guard try whileMapped() else { throw Failure.unavailable }
        guard !value.access.isEmpty, !value.identifier.isEmpty else { throw Failure.unavailable }
        let bytes = try JSONEncoder().encode(value)
        // Never downgrade a successful save to the legacy keychain. The
        // fallback in read() exists only to migrate existing entries.
        var query = key(profile,true)
        query[kSecValueData as String] = bytes
        query[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = client.add(query)
        if status == errSecDuplicateItem {
            guard client.update(key(profile, true), [kSecValueData as String: bytes]) == errSecSuccess else {
                throw Failure.unavailable
            }
        } else if status != errSecSuccess {
            throw Failure.unavailable
        }
        let cleanup = client.delete(key(profile, false))
        guard [errSecSuccess,errSecItemNotFound].contains(cleanup) else {
            throw Failure.cleanupRequired
        }
    }

    static func delete(_ profile: UUID, using client: AdvanziaKeychainClient = .system, whileRetired: () throws -> Bool = { true }) throws {
        attemptLock.lock()
        defer { attemptLock.unlock() }
        guard try whileRetired() else { throw Failure.unavailable }
        // An entitlement error does not prove a protected item is absent.
        // Attempt both stores before reporting whether cleanup is complete.
        var incomplete = false
        for protected in [true,false] {
            let status = client.delete(key(profile,protected))
            if ![errSecSuccess,errSecItemNotFound].contains(status) { incomplete = true }
        }
        if incomplete { throw Failure.cleanupRequired }
    }

    enum Failure: Error { case unavailable, cleanupRequired }
}

@MainActor
final class DABSession: NSObject, WKNavigationDelegate, ObservableObject {
    let web: WKWebView
    weak var browserHost: NSView?
    weak var detailsHost: NSView?
    weak var securePlusHost: NSView?
    var compactActive = false

    func attachBrowserHost(_ host: NSView, approval: Bool = false, securePlus: Bool = false) {
        if securePlus { securePlusHost = host }
        else if approval { detailsHost = host }
        else { browserHost = host }
        remountBrowser()
    }

    func detachBrowserHost(_ host: NSView) {
        if host === securePlusHost { securePlusHost = nil }
        if host === detailsHost { detailsHost = nil }
        if host === browserHost { browserHost = nil }
        remountBrowser()
    }

    func remountBrowser() {
        // A newly constructed background host must not steal an active sheet's
        // live WebView. A host disappearing is not the end of the session.
        guard let host = securePlusHost ?? detailsHost ?? browserHost else {
            web.removeFromSuperview()
            return
        }
        guard web.superview !== host else { return }
        DABWindowHost.mount(web, in: host)
        if host === securePlusHost { updateCompactLayout(compactActive) }
        else { restoreFullPageVisibility() }
    }

    func updateCompactLayout(_ active: Bool) {
        compactActive = active
        web.alphaValue = active || securePlusHost == nil || web.superview !== securePlusHost ? 1 : 0
    }

    func restoreFullPageVisibility() {
        if !compactActive, securePlusHost == nil || web.superview !== securePlusHost {
            web.alphaValue = 1
        }
    }
    var submittedFromCompact = false
    @Published var holdings: [[String]] = []
    @Published var total = ""
    @Published var failed = false
    @Published var depotHint: String?
    @Published var reading = false
    override init() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        web = WKWebView(frame: .zero, configuration: config)
        super.init()
        web.navigationDelegate = self
    }

    private var allowsContact: () -> Bool = { false }
    var permitted: Bool { allowsContact() }

    // Re-evaluate the live policy on every navigation, including redirects.
    func start(allowed: @escaping () -> Bool) {
        allowsContact = allowed
        guard permitted else { stop(); return }
        if let url = URL(string: "https://b2b.dab-bank.de/Tradingcenter/") {
            web.load(URLRequest(url: url))
        }
    }

    func stop() {
        allowsContact = { false }
        web.stopLoading()
        // Discard the active page as well: stopLoading alone leaves timers and AJAX alive.
        web.loadHTMLString("", baseURL: nil)
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        guard webView === web else { return }
        // Never paint a bank overview into the approval sheet during a redirect.
        if compactActive { webView.alphaValue = 0 }
        depotHint = nil
        holdings = []
        total = ""
        failed = false
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if webView === web { restoreFullPageVisibility() }
    }

    func readDepot() {
        depotHint = nil
        holdings = []
        total = ""
        failed = false
        guard DABTable.allowed(web.url), !web.isLoading else {
            depotHint = String(localized: "D00 · Bitte die DAB-Seite vollständig laden lassen und erneut prüfen.")
            return
        }
        let source = web.url
        reading = true
        web.evaluateJavaScript(DABTable.depotScript, in: nil, in: .defaultClient) { [weak self] result in
            guard let self else { return }
            self.reading = false
            guard self.permitted else { return }
            guard self.web.url == source, !self.web.isLoading else {
                self.depotHint = String(localized: "D13 · Die Seite hat sich geändert. Bitte erneut prüfen.")
                return
            }
            guard case .success(let value) = result, let data = value as? [String: Any] else {
                self.depotHint = String(localized: "D14 · WebKit konnte die Depotseite nicht auslesen.")
                return
            }
            if let code = data["error"] as? String {
                self.depotHint = DABTable.depotMessage(code, data)
                return
            }
            guard let rows = data["positions"] as? [[String]],
                  rows.allSatisfy({ $0.count == 13 }), let sum = data["total"] as? String else {
                self.depotHint = String(localized: "D15 · Die Tabellendaten wurden unvollständig übergeben.")
                return
            }
            self.failed = false
            self.holdings = rows
            self.total = sum
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        let action = navigationAction
        let url = action.request.url
        guard permitted else {
            decisionHandler(webView === web && url?.absoluteString == "about:blank" ? .allow : .cancel)
            return
        }
        guard ConsentRedirect.allowsMainFrame(url) else {
            decisionHandler(.cancel)
            return
        }
        if action.targetFrame == nil {
            decisionHandler(.cancel)
        } else {
            if webView === web, compactActive, action.navigationType == .formSubmitted,
               action.sourceFrame.isMainFrame, action.targetFrame?.isMainFrame == true,
               DABTable.allowed(url), url?.path.hasPrefix("/Tradingcenter/") == true {
                submittedFromCompact = true
            }
            decisionHandler(DABTable.allowed(url) ? .allow : .cancel)
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse,
                 decisionHandler: @escaping @MainActor (WKNavigationResponsePolicy) -> Void) {
        let url = response.response.url
        let blank = url?.absoluteString == "about:blank"
        decisionHandler(webView === web && (blank || (permitted && DABTable.allowed(url))) ? .allow : .cancel)
    }
}

// Keep one WebKit session and move it between two native window hosts.
// Neither the QR image nor a second copy of the TAN is passed to Swift.
@MainActor
enum DABWindowHost {
    static func mount(_ web: NSView, in host: NSView) {
        web.removeFromSuperview()
        web.translatesAutoresizingMaskIntoConstraints = true
        web.autoresizingMask = [.width, .height]
        web.alphaValue = 1
        web.frame = host.bounds
        host.addSubview(web)
    }
}

private struct DABBrowser: NSViewRepresentable {
    let session: DABSession
    var approval = false
    var securePlus = false
    func makeCoordinator() -> DABSession { session }

    func makeNSView(context: Context) -> NSView {
        let host = NSView(frame: NSRect(x: 0, y: 0, width: approval ? 410 : 900, height: 460))
        session.attachBrowserHost(host, approval: approval, securePlus: securePlus)
        return host
    }
    func updateNSView(_ view: NSView, context: Context) { session.remountBrowser() }
    static func dismantleNSView(_ view: NSView, coordinator session: DABSession) {
        session.detachBrowserHost(view)
    }
}

// Bound bank polling independently of the time the user needs for SecurePlus.
struct DABBatchBudget {
    struct Expired: Error {}
    private let deadline: ContinuousClock.Instant

    init(start: ContinuousClock.Instant = ContinuousClock().now, limit: Duration = .seconds(1200)) {
        deadline = start.advanced(by: limit)
    }

    func check(now: ContinuousClock.Instant = ContinuousClock().now) throws {
        if now >= deadline { throw Expired() }
    }
}

// Keep a selected attempt independent of an unfinished multi-product run.
struct DABAccountProgress {
    enum Result: Equatable, Sendable { case idle, incomplete, complete }
    private(set) var batch: Result = .idle
    private(set) var selected: Result = .idle
    private(set) var completionInFlight = false
    private(set) var closeAfterCompletion = false

    var result: Result {
        if batch == .incomplete || selected == .incomplete { return .incomplete }
        if batch == .complete || selected == .complete { return .complete }
        return .idle
    }

    func result(requiringBatch: Bool) -> Result {
        if requiringBatch && batch == .idle && selected != .idle { return .incomplete }
        return result
    }

    /// The durable completion call is the commit boundary. Cancellation before it
    /// leaves the batch incomplete; cancellation while a successful write returns
    /// cannot undo a connection timestamp or all the already imported products.
    @MainActor
    static func commitBatch(_ commit: @MainActor () async throws -> Void) async throws {
        try Task.checkCancellation()
        try await commit()
    }

    mutating func beginBatch() {
        batch = .incomplete
        selected = .idle
        completionInFlight = false
        closeAfterCompletion = false
    }

    mutating func beginCompletion() { completionInFlight = true }
    mutating func endCompletion(success: Bool) {
        completionInFlight = false
        finishBatch(success: success)
    }

    /// Stop bank contact immediately, but do not publish a terminal result
    /// until the already-authorized local commit reports its actual outcome.
    mutating func deferCloseIfCommitting() -> Bool {
        guard completionInFlight else { return false }
        closeAfterCompletion = true
        return true
    }

    mutating func finishBatch(success: Bool) { batch = success ? .complete : .incomplete }
    mutating func finishSelection(success: Bool) { selected = success ? .complete : .incomplete }
}

// Design: docs/DAB_IMPORT_UI.md
struct DABImportSheet: View {
    @StateObject private var session = DABSession()
    @Environment(\.dismiss) private var dismiss
    @Environment(AppModel.self) private var model
    @Environment(\.reportRedaction) private var redaction
    var connection: BankConnection? = nil
    var inline = false
    @State private var details = false
    @State private var awaitingBank = false
    @State private var openAfterApproval = false
    var accept: (Data) -> Void = { _ in }
    @State private var imported = 0
    @State private var accountProgress = DABAccountProgress()
    private var accountResult: DABAccountProgress.Result {
        let inRun = connection.map { model.syncRun?.running?.connectionID == $0.id } ?? false
        return accountProgress.result(requiringBatch: inRun)
    }
    private var synced: Bool { accountResult == .complete }
    private var blocked: Bool {
        if let connection { return model.bankingGate(for: connection) != nil }
        return model.bankingGate(forNew: .dab) != nil
    }

    private func checkSession(_ pin: VaultPin) throws {
        try Task.checkCancellation()
        guard model.isCurrent(pin), session.permitted else { throw CancellationError() }
    }
    @State private var saving = false
    @State private var notice = ""
    @State private var confirmManual = false
    @State private var manualSelectionOnly = false
    @State private var manualSelectionRef: String?

    private enum Phase: Hashable { case checking, setup, signingIn, challenge, browser, running, result }
    @State private var phase: Phase = .checking
    @State private var profile: UUID?
    @State private var incarnation: Int64?
    @State private var presentationRevision: Int?
    @State private var finishedPresentation = false
    @State private var access = ""
    @State private var identifier = ""
    @State private var remembered = false
    @State private var rememberedAccessSuffix: String?
    @State private var allExcluded = false
    @State private var keyHint = ""
    @State private var quickTask: Task<Void,Never>?
    @State private var pendingAccess: DABAccess?
    @State private var started = false

    private var browserVisible: Bool {
        connection == nil || phase == .browser || phase == .challenge
    }

    private func prepareQuick() async {
        guard let c = connection, !started, !model.isDemo else {
            if connection == nil || model.isDemo { phase = .browser }
            return
        }
        started = true
        do {
            guard let incarnation, let pin = model.pinVault() else { phase = .browser; return }
            let id = c.id
            let candidate = UUID().uuidString
            let storedProfile = try await pin.run {
                try $0.dabCredentialProfile(connectionId: id, incarnation: incarnation, candidate: candidate)
            }
            try checkSession(pin)
            guard let uuid = UUID(uuidString: storedProfile) else { throw DABSecrets.Failure.unavailable }
            profile = uuid
            let stored = try await Task.detached { try DABSecrets.read(uuid) }.value
            try Task.checkCancellation()
            guard let stored else { phase = .setup; return }
            remembered = true
            rememberedAccessSuffix = stored.access.count > 4 ? String(stored.access.suffix(4)) : nil
            guard stored.requiresConfirmation != true else {
                keyHint = String(localized: "Bitte Zugangsdaten erneut eingeben. Die letzte Anmeldung wurde nicht bestätigt.")
                phase = .setup
                return
            }
            beginQuick(stored, persist: false)
        } catch {
            phase = .browser
            keyHint = String(localized: "Schlüsselbund nicht verfügbar. Bitte direkt bei der DAB anmelden.")
        }
    }

    private func retireUncleanProfile(_ uuid: UUID, _ id: Int64, _ pin: VaultPin) async {
        guard let incarnation else { return }
        let next = UUID()
        do {
            try await pin.run {
                try $0.dabRotateCredentialProfile(connectionId: id, incarnation: incarnation,
                                                  previous: uuid.uuidString, candidate: next.uuidString)
            }
            if model.isCurrent(pin), profile == uuid {
                profile = next
                remembered = false
                rememberedAccessSuffix = nil
            }
            // A failed deletion remains queued. A restored live profile must
            // never be deleted on the strength of the old rotation alone.
            try await deleteRetiredProfile(uuid, pin)
        } catch { }
    }

    private func deleteRetiredProfile(_ uuid: UUID, _ pin: VaultPin) async throws {
        guard model.isCurrent(pin), presentationRevision == model.vaultRevision else { throw CancellationError() }
        try await pin.run { vault in
            try DABSecrets.delete(uuid, whileRetired: {
                try vault.dabKeychainRemovals().contains { UUID(uuidString: $0) == uuid }
            })
            try vault.acknowledgeDabKeychainRemovals(removed: [uuid.uuidString])
        }
    }

    private func forgetQuick() {
        guard let uuid = profile, let id = connection?.id, let incarnation, let pin = model.pinVault() else { return }
        quickTask?.cancel()
        pendingAccess = nil
        phase = .checking
        quickTask = Task { @MainActor in
            let next = UUID()
            do {
                // Invalidate the old mapping and queue cleanup atomically. Even
                // if Keychain removal fails, the old credentials cannot be reused.
                try await pin.run {
                    try $0.dabRotateCredentialProfile(connectionId: id, incarnation: incarnation,
                                                     previous: uuid.uuidString, candidate: next.uuidString)
                }
                guard model.isCurrent(pin), !Task.isCancelled else { return }
                profile = next
                remembered = false
                rememberedAccessSuffix = nil
                try await deleteRetiredProfile(uuid, pin)
                keyHint = String(localized: "Gespeicherte DAB-Anmeldung entfernt.")
            } catch {
                keyHint = String(localized: "Schlüsselbund-Eintrag konnte nicht entfernt werden.")
            }
            phase = .browser
        }
    }

    private func beginQuick(_ value: DABAccess, persist: Bool) {
        details = false
        guard !saving, let c = connection, !model.isDemo, let original = model.pinVault() else { return }
        let revision = model.vaultRevision
        access = ""
        identifier = ""
        phase = .signingIn
        keyHint = ""
        quickTask = Task { @MainActor in
            let web = session.web
            var attempted = false
            var manualContinuation = false
            var waits = 0
            var code = "L01"
            @MainActor func stillCurrent() -> Bool {
                session.permitted && model.isCurrent(original) && model.vaultRevision == revision
                    && model.webLoginConnection?.id == c.id
                    && model.connections.contains(where: { $0.id == c.id && $0.connector == .dab })
            }
            for _ in 0..<70 {
                do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
                guard stillCurrent() else { break }
                guard !web.isLoading, DABTable.allowed(web.url), web.url?.path.hasPrefix("/Tradingcenter") == true else { continue }
                if attempted {
                    let state = try? await web.callAsyncJavaScript("return " + DABLogin.script,
                        arguments: ["submit":false], in:nil, contentWorld:.defaultClient)
                    if state as? String == "signedIn" || state as? String == "challenge" { break }
                    waits += 1
                    if waits >= 8 {
                        // The user may now correct the bank form manually.
                        // Never save credentials whose actual submission is uncertain.
                        pendingAccess = nil
                        manualContinuation = true
                        break
                    }
                    continue
                }
                let probe = try? await web.callAsyncJavaScript("return " + DABLogin.script,
                    arguments: ["submit":false], in:nil, contentWorld:.defaultClient)
                guard !Task.isCancelled else { return }
                guard stillCurrent() else { break }
                if probe as? String == "loading" { continue }
                if probe as? String == "signedIn" {
                    // A session that was already signed in is not proof that
                    // these credentials were used. Require manual confirmation.
                    phase = .browser
                    return
                }
                if probe as? String == "form" { code = "L02" }
                if probe as? String == "manual" { code = "L04" }
                guard stillCurrent(), probe as? String == "ready", !web.isLoading, DABTable.allowed(web.url) else { break }
                if !persist {
                    guard let uuid = profile else { break }
                    let pin = original
                    let key = AppModel.portalStoreKey(c.id)
                    do {
                        try await pin.run { vault in
                            try DABSecrets.reserveAttempt(value, uuid, whileMapped: {
                                (try vault.getSetting(key: key)).flatMap(UUID.init(uuidString:)) == uuid
                            })
                        }
                    } catch {
                        if case .cleanupRequired? = error as? DABSecrets.Failure {
                            await retireUncleanProfile(uuid, c.id, pin)
                        }
                        guard model.isCurrent(pin), !Task.isCancelled else { return }
                        phase = .setup
                        keyHint = String(localized: "Automatische Anmeldung gestoppt. Bitte Zugangsdaten erneut eingeben.")
                        return
                    }
                    guard !Task.isCancelled else { return }
                    guard stillCurrent(), !web.isLoading, DABTable.allowed(web.url) else { break }
                }
                attempted = true
                let result = try? await web.callAsyncJavaScript("return " + DABLogin.script,
                    arguments: ["submit":true,"access":value.access,"identifier":value.identifier],
                    in:nil, contentWorld:.defaultClient)
                guard !Task.isCancelled else { return }
                if result as? String == "click" {
                    pendingAccess = nil
                    phase = .browser
                    keyHint = "L03" + String(localized: " · Automatische Anmeldung nicht bestätigt. Bitte DAB-Seite prüfen.")
                    return
                }
                if result as? String == "sent" {
                    pendingAccess = value
                } else if result == nil && web.isLoading {
                    // The click may have navigated before WebKit returned. Do
                    // not retry, but do not claim a verified credential submission.
                    pendingAccess = nil
                    manualContinuation = true
                } else { attempted = false; break }
            }
            guard !Task.isCancelled else { return }
            if attempted && !manualContinuation && stillCurrent() && incarnation != nil && !saving {
                phase = .challenge
                syncAll()
            } else {
                pendingAccess = nil
                phase = .browser
                keyHint = code + String(localized: " · Automatische Anmeldung nicht bestätigt. Bitte DAB-Seite prüfen.")
            }
        }
    }

    private func saveAfterLogin(_ pin: VaultPin, manualLogin: Bool) async {
        let pending = manualLogin ? nil : pendingAccess
        pendingAccess = nil
        guard let pending, let uuid = profile, let id = connection?.id else { return }
        do {
            let key = AppModel.portalStoreKey(id)
            try await pin.run { vault in
                try DABSecrets.save(pending, uuid, whileMapped: {
                    (try vault.getSetting(key: key)).flatMap(UUID.init(uuidString:)) == uuid
                })
            }
            guard model.isCurrent(pin), session.permitted else { return }
            remembered = true
            rememberedAccessSuffix = pending.access.count > 4 ? String(pending.access.suffix(4)) : nil
            keyHint = String(localized: "Schnellabruf für diesen Zugang aktiviert.")
        } catch {
            if case .cleanupRequired? = error as? DABSecrets.Failure {
                await retireUncleanProfile(uuid, id, pin)
            }
            guard model.isCurrent(pin), session.permitted else { return }
            keyHint = String(localized: "Anmeldung erfolgreich. Der Schlüsselbund konnte die Daten nicht speichern.")
        }
    }

    @ViewBuilder private var quickPanel: some View {
        VStack(spacing: 16) {
            if phase == .setup {
                Image(systemName: "lock.shield").appFont(.largeTitle)
                Text("DAB-Schnellabruf einrichten").appFont(.headline)
                if let connection { Text(verbatim: connection.loginName.isEmpty ? connection.displayName : connection.loginName).sensitive() }
                Text("Optional. Nach erfolgreicher Anmeldung speichert GiroCrab die Zugangsdaten im lokalen macOS-Schlüsselbund. SecurePlus bleibt bei der DAB.")
                    .multilineTextAlignment(.center)
                SecureField("Zugangsnummer", text: $access)
                SecureField("Identifier", text: $identifier)
                Button("Anmelden und Schnellabruf aktivieren") {
                    beginQuick(DABAccess(access:access.trimmingCharacters(in:.whitespacesAndNewlines),
                        identifier:identifier), persist:true)
                }.disabled(access.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty || identifier.isEmpty)
                    .buttonStyle(.borderedProminent)
                Button("Ohne Speichern im Browser anmelden") { access = ""; identifier = ""; phase = .browser }
            } else {
                if phase != .result { ProgressView() }
                switch phase {
                case .checking: Text("Schlüsselbund wird geprüft …")
                case .signingIn: Text("Anmeldung bei der DAB …")
                case .running: Text("DAB-Abruf läuft").appFont(.headline)
                case .result: Text("DAB-Abruf").appFont(.headline)
                default: EmptyView()
                }
                if phase == .running || phase == .result {
                    Text(verbatim: notice).multilineTextAlignment(.center).sensitive()
                }
                if phase == .signingIn {
                    Button("Zur manuellen Anmeldung") { quickTask?.cancel(); pendingAccess = nil; phase = .browser }
                }
            }
        }.frame(maxWidth: 480).padding().sensitive()
    }

    private func finishLogin() {
        if !finishedPresentation, presentationRevision == model.vaultRevision,
           let c = connection, model.webLoginConnection?.id == c.id {
            if accountProgress.deferCloseIfCommitting() { return }
            finishedPresentation = true
            if allExcluded {
                model.skipDABLogin(c)
            } else if synced {
                model.completeDABLogin(c, imported: imported)
            } else if accountResult == .incomplete {
                model.failDABLogin(c)
            } else {
                model.cancelWebLogin()
            }
        }
    }

    private func finish() {
        if accountProgress.deferCloseIfCommitting() { return }
        finishLogin()
        if inline { details = false } else { dismiss() }
    }

    @State private var batch: Task<Void, Never>?
    @State private var compact = false
    @State private var fullPage = false
    @State private var layoutHint = ""

    private func showSecurePlus(_ enabled: Bool) async -> Bool {
        let web = session.web
        guard session.permitted, !web.isLoading, DABTable.allowed(web.url) else {
            session.updateCompactLayout(false)
            return false
        }
        let result = try? await web.callAsyncJavaScript("return " + DABLogin.compactScript,
            arguments: ["compact":enabled], in: nil, contentWorld: .defaultClient)
        guard session.permitted, !Task.isCancelled else { return false }
        if let code = result as? String, ["Q01a","Q01b","Q01c","Q02","Q03","Q04","Q05"].contains(code) {
            layoutHint = code + String(localized: " · Bitte die Anmeldung direkt auf der DAB-Seite abschließen.")
        } else { layoutHint = "" }
        let active = result as? Bool == true
        session.updateCompactLayout(active)
        return active
    }

    // Manual login can reach the challenge before "Alle synchronisieren".
    // Present the same dialog without starting a batch or changing storage preferences.
    private func watchManualLogin() async {
        guard phase == .browser else { return }
        // At most five minutes per manual-login phase. The original bank page
        // remains available if the challenge arrives later.
        for _ in 0..<600 {
            do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
            guard phase == .browser, !saving, !synced,
                  !session.web.isLoading, !fullPage || compact else { continue }
            let active = await showSecurePlus(!fullPage)
            guard !Task.isCancelled, phase == .browser, !saving else { continue }
            compact = active
        }
        guard !Task.isCancelled, phase == .browser, !saving, compact else { return }
        fullPage = true
        _ = await showSecurePlus(false)
        guard !Task.isCancelled, phase == .browser, !saving else { return }
        compact = false
        if inline { details = true }
    }

    @State private var checkApproval = false
    @State private var navigating = false
    @State private var emptyPeriods = 0

    private func step(_ product: String, _ mode: String, _ wanted: String) async throws -> [String:Any] {
        try Task.checkCancellation()
        guard session.permitted else { throw CancellationError() }
        let web = session.web
        guard !web.isLoading, DABTable.allowed(web.url) else { return ["state":"wait"] }
        let result = try await web.callAsyncJavaScript("return " + DABTable.batchScript,
            arguments: ["product":product,"mode":mode,"wanted":wanted], in: nil, contentWorld: .defaultClient)
        return result as? [String:Any] ?? ["state":"wait"]
    }

    private func setPeriod(_ number: String, _ dates: [String], budget: DABBatchBudget) async throws -> String? {
        let web = session.web
        var mode = "set"
        var next = 0
        var stable = false
        for tick in 0..<38 {
            try await Task.sleep(for: .milliseconds(400))
            try budget.check()
            guard !web.isLoading, DABTable.allowed(web.url) else { continue }
            guard session.permitted else { throw CancellationError() }
            let action = tick < next ? "poll" : mode
            let result: Any?
            do {
                result = try await web.callAsyncJavaScript("return " + DABTable.periodScript,
                    arguments: ["mode":action,"wanted":number,"today":dates[0],"starts":Array(dates.dropFirst())],
                    in: nil, contentWorld: .defaultClient)
            } catch {
                guard web.isLoading else { throw error }
                mode = "poll"
                continue
            }
            let state = result as? String
            if state == "ready" && stable { return nil }
            stable = state == "ready"
            switch state {
            case "radio": next = tick + 3
            case "changed": mode = "submit"; next = tick + 5
            case "submitted": mode = "poll"
            case "filter": return String(localized: "Z01 Zeitraumwahl fehlt")
            case "search": return String(localized: "Z02 Suche fehlt")
            case "blocked": return String(localized: "Z03 Auswahl geändert")
            default: break
            }
        }
        return String(localized: "Z04 30 Tage nicht bestätigt")
    }

    private func reach(_ product: String, _ wanted: String = "", reopen: Bool = false, budget: DABBatchBudget) async throws -> [String:Any] {
        var mode = reopen ? "reopen" : (wanted.isEmpty ? "open" : "select")
        var previous = ""
        var repeats = 0
        var reason = "loading"
        for _ in 0..<45 {
            try await Task.sleep(for: .milliseconds(400))
            try budget.check()
            let result: [String:Any]
            do {
                result = try await step(product, mode, wanted)
            } catch {
                // A full navigation can destroy the JS context before click() returns.
                guard session.web.isLoading else { throw error }
                mode = "inspect"
                continue
            }
            let state = result["state"] as? String ?? "wait"
            reason = result["reason"] as? String ?? "loading"
            if state == "moving" { mode = "inspect" }
            let key = state + (result["current"] as? String ?? "")
            repeats = previous == key ? repeats + 1 : 0
            previous = key
            if state == "ready" && repeats >= 2 { return result }
            if ["empty","selector","ambiguous","choice","link"].contains(state) && repeats >= 6 { return result }
        }
        if reason == "session" || reason == "challenge" { throw CancellationError() }
        return ["state":"timeout","reason":reason]
    }

    private func syncAll(manualLogin: Bool = false) {
        guard !saving, session.permitted, let connection, let incarnation, let pin = model.pinVault() else { return }
        if manualLogin { pendingAccess = nil }
        accountProgress.beginBatch()
        allExcluded = false
        saving = true
        session.depotHint = nil
        session.failed = false
        session.holdings = []
        session.total = ""
        emptyPeriods = 0
        awaitingBank = false
        checkApproval = false
        if phase == .challenge { fullPage = false }
        layoutHint = ""
        session.submittedFromCompact = false
        notice = manualLogin
            ? String(localized: "L03 · Falls das Anmeldeformular noch sichtbar ist, einmal „Login“ anklicken. Nach der TAN-Eingabe und erfolgreicher Anmeldung unten bestätigen.")
            : String(localized: "QR-Code mit SecurePlus scannen und TAN bei der DAB eingeben. Erst nach erfolgreicher Anmeldung unten bestätigen.")
        batch = Task { @MainActor in
            var completed = false
            var needsManualConfirmation = false
            var timedOut = false
            var done = 0
            var exclusions = 0
            var capturedRefs: [String] = []
            var failures: [String] = []
            let before = imported
            defer {
                // Local task flags must be cleared even if the vault or banking
                // permission changed. Only external effects require the original session.
                let current = model.isCurrent(pin) && session.permitted
                saving = false
                if navigating { phase = .result }
                if phase == .challenge { fullPage = true; phase = .browser }
                layoutHint = ""
                session.updateCompactLayout(false)
                session.submittedFromCompact = false
                if compact {
                    compact = false
                    if current { Task { @MainActor in _ = await showSecurePlus(false) } }
                }
                pendingAccess = nil
                navigating = false
                batch = nil
                // A policy lock stopped the browser, but a durable completion
                // that was already in flight may have succeeded. Publish only
                // in the original vault/presentation and never contact the bank.
                if accountProgress.closeAfterCompletion {
                    if model.isCurrent(pin), presentationRevision == model.vaultRevision,
                       model.webLoginConnection?.id == connection.id {
                        model.reloadAll()
                        model.checkPendingAccountSelection()
                        finish()
                    }
                } else if current {
                    model.reloadAll()
                    model.checkPendingAccountSelection()
                    if inline && !details && model.webLoginConnection?.id == connection.id && !needsManualConfirmation {
                        model.toast = timedOut
                            ? "A10 · " + String(localized: "Zeitüberschreitung")
                            : allExcluded ? String(localized: "DAB: Alle Produkte bewusst übersprungen.")
                            : completed ? String(localized: "DAB-Abruf abgeschlossen.")
                            : String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")
                        finish()
                    }
                }
            }
            do {
                let id = connection.id
                try checkSession(pin)
                var loggedIn = false
                for _ in 0..<600 {
                    try await Task.sleep(for: .milliseconds(500))
                    try checkSession(pin)
                    if phase == .challenge {
                        guard !session.web.isLoading else { continue }
                        // Even a confirmed automatic click can return to the
                        // credential form, where the user may change the login.
                        if pendingAccess != nil {
                            let state = try? await session.web.callAsyncJavaScript("return " + DABLogin.script,
                                arguments: ["submit":false], in:nil, contentWorld:.defaultClient)
                            try checkSession(pin)
                            if let state = state as? String, ["ready","manual","form","pending","blocked"].contains(state) {
                                pendingAccess = nil
                            }
                        }
                        // A layout probe never submits the bank form or reads the QR payload or TAN.
                        let active = await showSecurePlus(!fullPage)
                        try checkSession(pin)
                        if compact && !active && !fullPage { awaitingBank = true }
                        compact = active
                        if active {
                            awaitingBank = false
                            session.submittedFromCompact = false
                            checkApproval = false
                            continue
                        }
                        guard checkApproval || session.submittedFromCompact || awaitingBank else { continue }
                        session.submittedFromCompact = false
                    }
                    checkApproval = false
                    let login = try? await step("cash", "login", "")
                    try checkSession(pin)
                    if login?["state"] as? String == "signedIn" {
                        loggedIn = true
                        break
                    }
                    if phase == .challenge && !awaitingBank {
                        notice = String(localized: "Anmeldung noch nicht erkannt. Bitte warten, bis die DAB-Übersicht erscheint, und erneut bestätigen.")
                    }
                    phase = .challenge
                }
                guard loggedIn else { notice = String(localized: "A01 · Anmeldung nicht erkannt. Bitte nach SecurePlus erneut starten."); return }
                try checkSession(pin)
                if !manualLogin && pendingAccess == nil {
                    needsManualConfirmation = true
                    phase = .browser
                    fullPage = true
                    if inline { details = true }
                    return
                }
                // Successful bank authentication alone does not identify the selected
                // GiroCrab login. Both manual and quick sync use its known products.
                let selection = try await pin.run { try $0.connectionAccountSelectionSnapshot(connectionId: id) }
                try checkSession(pin)
                guard selection.dabIncarnation == incarnation else { return }
                let knownProducts = DABTable.knownProducts(selection.choices)
                let budget = DABBatchBudget()
                awaitingBank = false
                phase = .running
                navigating = true
                // Do not confirm newly entered or reserved credentials until
                // the selected login's products have actually been verified.
                for product in ["cash","depot"] {
                    try budget.check()
                    let label = product == "cash" ? String(localized: "Konto") : String(localized: "Depot")
                    notice = label + String(localized: " · Auswahlliste wird geladen …")
                    let first: [String:Any]
                    do { first = try await reach(product, budget: budget) }
                    catch is CancellationError { throw CancellationError() }
                    catch is DABBatchBudget.Expired { throw DABBatchBudget.Expired() }
                    catch {
                        try checkSession(pin)
                        failures.append(label + " A07")
                        continue
                    }
                    try checkSession(pin)
                    guard let numbers = first["numbers"] as? [String], let current = first["current"] as? String else {
                        failures.append(label + " · " + batchCode(first))
                        continue
                    }
                    let order = [current] + numbers.filter { $0 != current }
                    var reopen = false
                    for (index, number) in order.enumerated() {
                        try checkSession(pin)
                        try budget.check()
                        let item = label + " …" + String(number.suffix(4))
                        if let knownProducts, !DABTable.scopeAllows(knownProducts, product, number) {
                            failures.append(item + " N04")
                            continue
                        }
                        notice = item + " · " + String(index + 1) + String(localized: " von ") + String(order.count)
                        do {
                            // A failed switch or filter can leave stale rows or a different selection.
                            if reopen {
                                let overview = try await reach(product, reopen: true, budget: budget)
                                try checkSession(pin)
                                guard overview["state"] as? String == "ready",
                                      (overview["numbers"] as? [String])?.contains(number) == true else {
                                    failures.append(item + " " + batchCode(overview))
                                    continue
                                }
                            }
                            reopen = true
                            let page = try await reach(product, number, budget: budget)
                            try checkSession(pin)
                            guard page["state"] as? String == "ready", page["current"] as? String == number else {
                                failures.append(item + " " + batchCode(page))
                                continue
                            }
                            let dates = product == "cash" ? DABTable.periodDates(Date()) : []
                            if product == "cash" {
                                notice += String(localized: " · Letzte 30 Tage")
                                guard dates.count == 3 else { failures.append(item + " Z04"); continue }
                                if let issue = try await setPeriod(number, dates, budget: budget) {
                                    failures.append(item + " " + issue)
                                    continue
                                }
                            }
                            try checkSession(pin)
                            try budget.check()
                            let captured = await capture(connection.id, incarnation, pin, product, number, dates, knownProducts: knownProducts)
                            // A successful write remains committed even if cancellation arrives
                            // while its checkpoint is running.
                            switch captured {
                            case .stored(let reference):
                                capturedRefs.append(reference); done += 1; reopen = false
                            case .excluded:
                                exclusions += 1
                                reopen = false
                            case .incomplete:
                                failures.append(item + " " + String(notice.prefix(3)))
                            }
                            try checkSession(pin)
                        } catch is CancellationError { throw CancellationError() }
                        catch is DABBatchBudget.Expired { throw DABBatchBudget.Expired() }
                        catch {
                            try checkSession(pin)
                            failures.append(item + " A07")
                            reopen = true
                        }
                    }
                }
                try checkSession(pin)
                if failures.isEmpty && done > 0 {
                    accountProgress.beginCompletion()
                    do {
                        try await DABAccountProgress.commitBatch {
                            try await pin.run { [capturedRefs] in
                                try $0.completeDabAccountSync(connectionId: id, incarnation: incarnation, capturedRefs: capturedRefs)
                            }
                        }
                        accountProgress.endCompletion(success: true)
                    } catch {
                        accountProgress.endCompletion(success: false)
                        throw error
                    }
                    await pin.checkpoint()
                    // Do not publish into a replaced/locked vault, but an ordinary
                    // stop cannot turn a successfully committed batch into a failure.
                    guard model.isCurrent(pin), session.permitted else { return }
                    if !manualLogin && !Task.isCancelled { await saveAfterLogin(pin, manualLogin: false) }
                    guard model.isCurrent(pin), session.permitted else { return }
                }
                if failures.isEmpty, done == 0, exclusions > 0 {
                    allExcluded = try await pin.run {
                        try $0.dabHasNoActiveAccounts(connectionId: id, incarnation: incarnation)
                    }
                    guard model.isCurrent(pin), session.permitted else { return }
                    if allExcluded {
                        accountProgress.finishBatch(success: true)
                        completed = true
                        // Excluded products are an intentional skip, not proof
                        // of a completed account fetch or credential confirmation.
                        pendingAccess = nil
                        notice = String(localized: "DAB: Alle Produkte bewusst übersprungen.")
                        return
                    }
                }
                accountProgress.finishBatch(success: failures.isEmpty && done > 0)
                completed = synced
                notice = String(done) + String(localized: " erfolgreich · ") + String(localized: "\(imported - before) neue Buchungen")
                if emptyPeriods > 0 { notice += " · " + String(emptyPeriods) + String(localized: " ohne Umsätze im Zeitraum") }
                if !failures.isEmpty { notice += String(localized: " · Bitte prüfen: ") + failures.joined(separator: ", ") }
                if failures.contains(where: { $0.hasSuffix(" N04") }) {
                    needsManualConfirmation = true
                    if inline { details = true }
                    notice += "\n" + String(localized: "N04 · Neues Konto oder Depot bitte einzeln bestätigen.")
                }
            } catch {
                guard model.isCurrent(pin), session.permitted else { return }
                if error is DABBatchBudget.Expired {
                    timedOut = true
                    notice = "A10 · " + String(localized: "Zeitüberschreitung") + " · " + String(done) + String(localized: " erfolgreich")
                } else {
                    notice = (Task.isCancelled ? String(localized: "Gestoppt") : String(localized: "A07 · Abruf unterbrochen")) + " · " + String(done) + String(localized: " erfolgreich")
                }
            }
        }
    }

    private func batchCode(_ page: [String:Any]) -> String {
        switch page["state"] as? String {
        case "link": return String(localized: "A02 Übersicht fehlt")
        case "selector": return String(localized: "A03 Auswahl fehlt")
        case "ambiguous": return String(localized: "A04 Nummern nicht eindeutig")
        case "choice": return String(localized: "A05 Wechsel nicht möglich")
        case "empty": return String(localized: "A06 Tabelle fehlt")
        default:
            switch page["reason"] as? String {
            case "route": return String(localized: "A08a Übersicht nicht erreicht")
            case "number": return String(localized: "A08b Auswahl unverändert")
            case "rows": return String(localized: "A08c Alte Tabellenzeilen noch sichtbar")
            case "session": return String(localized: "A08d Anmeldung oder Seitenaufbau nicht bestätigt")
            default: return String(localized: "A08e Seite nicht fertig geladen")
            }
        }
    }

    private func confirmVisibleProduct() {
        let web = session.web
        guard !saving, let pin = model.pinVault(), session.permitted,
              DABTable.allowed(web.url), !web.isLoading else { return }
        let source = web.url
        manualSelectionOnly = true
        manualSelectionRef = nil
        saving = true
        Task { @MainActor in
            defer {
                saving = false
                if manualSelectionRef == nil, model.isCurrent(pin), session.permitted {
                    notice = String(localized: "N01 · Kein eindeutiges Konto ausgewählt. Bitte Konto- oder Depotübersicht öffnen.")
                }
            }
            do {
                try checkSession(pin)
                let value = try await web.callAsyncJavaScript("return " + DABTable.snapshotScript,
                    arguments: [:], in:nil, contentWorld:.defaultClient)
                try checkSession(pin)
                guard web.url == source, !web.isLoading, let info = value as? [String:Any],
                      let ref = DABTable.selectedProductRef(info) else { return }
                manualSelectionRef = ref
                confirmManual = true
            } catch { }
        }
    }

    private func syncVisible() {
        let web = session.web
        guard let c = connection, let incarnation, let pin = model.pinVault(), !saving,
              DABTable.allowed(web.url), !web.isLoading else {
            notice = String(localized: "Bitte warten, bis die Bankseite geladen ist.")
            return
        }
        guard let selected = manualSelectionRef else { return }
        manualSelectionRef = nil
        let id = c.id
        allExcluded = false
        saving = true
        notice = String(localized: "Auswahl wird geprüft …")
        Task { @MainActor in
            defer { saving = false }
            let result = await capture(id, incarnation, pin, manualSelection: selected)
            guard model.isCurrent(pin), session.permitted else { return }
            if case .stored = result { accountProgress.finishSelection(success: true) }
            else { accountProgress.finishSelection(success: false) }
        }
    }

    private enum DABCaptureOutcome {
        case stored(String), excluded, incomplete
    }

    private func capture(_ id: Int64, _ incarnation: Int64, _ pin: VaultPin, _ product: String? = nil, _ expected: String? = nil, _ dates: [String] = [], knownProducts: Set<String>? = nil, manualSelection: String? = nil) async -> DABCaptureOutcome {
        let web = session.web
        let source = web.url
        do {
            try checkSession(pin)
            let value = try await web.callAsyncJavaScript("return " + DABTable.snapshotScript, arguments: [:], in: nil, contentWorld: .defaultClient)
            try checkSession(pin)
            guard web.url == source, !web.isLoading, let info = value as? [String:Any],
                  let number = info["number"] as? String else {
                notice = String(localized: "N01 · Kein eindeutiges Konto ausgewählt. Bitte Konto- oder Depotübersicht öffnen.")
                return .incomplete
            }
            guard expected == nil || (expected == number && (product == "depot" ? info["depot"] != nil : info["cash"] != nil)) else {
                notice = String(localized: "A09 · Auswahl geändert.")
                return .incomplete
            }
            session.depotHint = nil
            if let depot = info["depot"] as? [String:Any], let code = depot["error"] as? String {
                notice = DABTable.depotMessage(code, depot)
                return .incomplete
            }
            let payload: [String:Any]
            if let depot = info["depot"] as? [String:Any],
               let rows = depot["positions"] as? [[String]], let sum = depot["total"] as? String {
                payload = ["product":"depot","number":number,"balance":sum,"date":"","opening":"","rows":rows]
            } else if let table = info["cash"] as? [[String]], let currency = DABTable.cashCurrency(DABTable.cashTable(table)), let rows = DABTable.bookings(table),
                      let start = table.last, let end = table.first, let date = end[0].split(whereSeparator: { $0.isWhitespace }).last {
                guard expected == nil || DABTable.coversPeriod(table, dates) else {
                    notice = String(localized: "Z04 · Zeitraum nicht mehr bestätigt.")
                    return .incomplete
                }
                payload = ["product":"cash","currency":currency,"number":number,"balance":end[1],"date":String(date),"opening":start[1],"rows":rows]
            } else {
                notice = String(localized: "N02 · Bitte gebuchte Umsätze bis heute öffnen. Währung und Salden müssen zur Umsatzliste passen.")
                return .incomplete
            }
            let capturedProduct = payload["product"] as? String ?? ""
            if let manualSelection, manualSelection != "\(capturedProduct):\(number)" {
                notice = String(localized: "A09 · Auswahl geändert.")
                return .incomplete
            }
            if let knownProducts, !DABTable.scopeAllows(knownProducts, capturedProduct, number) {
                notice = String(localized: "N04 · Neues Konto oder Depot bitte einzeln bestätigen.")
                return .incomplete
            }
            let json = String(decoding: try JSONSerialization.data(withJSONObject: payload), as: UTF8.self)
            try Task.checkCancellation()
            let summary = try await pin.run { try $0.importDabSnapshot(connectionId: id, incarnation: incarnation, snapshotJson: json) }
            let partial = !summary.warnings.isEmpty || summary.historyIncomplete || summary.approvalSkipped
            let kind = payload["product"] as? String ?? "cash"
            let currency = payload["currency"] as? String ?? "EUR"
            let outcome: DABCaptureOutcome = partial ? .incomplete
                : summary.accountsUpdated > 0 ? .stored(currency == "EUR" ? "\(kind):\(number)" : "cash:\(currency):\(number)")
                : summary.accountsExcluded > 0 ? .excluded : .incomplete
            // The import transaction already committed. Keep that outcome even
            // if permission changes during the checkpoint; never publish to a new vault.
            if summary.accountsUpdated > 0 { imported += Int(summary.transactionsImported) }
            await pin.checkpoint()
            guard model.isCurrent(pin), session.permitted else { return outcome }
            if expected == nil || partial || summary.accountsUpdated == 0 {
                model.reloadAll()
                model.checkPendingAccountSelection()
            }
            guard summary.accountsUpdated > 0 else {
                notice = String(localized: "DAB: Konto oder Depot übersprungen.")
                return outcome
            }
            guard !partial else {
                notice = String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")
                return .incomplete
            }
            notice = String(localized: "Aktualisiert · Endziffern ") + String(number.suffix(4)) + " · " + (payload["currency"] as? String ?? "EUR") + " · " + String(localized: "\(Int(summary.transactionsImported)) neue Buchungen")
            if product != "depot", payload["product"] as? String == "cash", (payload["rows"] as? [[String]])?.isEmpty == true {
                emptyPeriods += 1
                notice += String(localized: " · Keine Umsätze im Zeitraum")
            }
            return outcome
        } catch {
            guard model.isCurrent(pin), session.permitted else { return .incomplete }
            notice = String(localized: "N03 · Übernahme nicht bestätigt. Bitte Konto, Datumsformat und Salden prüfen.")
            return .incomplete
        }
    }

    private var inlineText: String {
        if !layoutHint.isEmpty { return layoutHint }
        switch phase {
        case .checking, .signingIn: return String(localized: "DAB · Anmeldung läuft …")
        case .setup: return String(localized: "DAB · Schnellabruf einrichten")
        case .challenge:
            if awaitingBank { return String(localized: "DAB · Anmeldung wird geprüft …") }
            if notice.hasPrefix("L03") && !compact { return String(localized: "DAB · Bitte Login auf der Bankseite bestätigen.") }
            return String(localized: "DAB · Warte auf SecurePlus …")
        case .running, .result: return "DAB · " + notice
        case .browser: return keyHint.isEmpty ? String(localized: "DAB · Anmeldung erforderlich") : keyHint
        }
    }

    private var status: some View {
        HStack(spacing: 10) {
            if saving || phase == .checking || phase == .signingIn {
                ProgressView().controlSize(.small)
            }
            Text(verbatim: inlineText).appFont(.callout).lineLimit(3).sensitive()
                .frame(maxWidth: 250, alignment: .leading)
            if phase == .setup || phase == .browser || (phase == .challenge && !compact) {
                Button(phase == .setup ? String(localized: "Einrichten") : String(localized: "DAB-Seite")) {
                    fullPage = true
                    details = true
                }
            }
            Button("Stoppen") {
                if let batch { batch.cancel() } else { quickTask?.cancel(); finish() }
            }
        }
        .padding(6)
        .background {
            DABBrowser(session: session).frame(width: 1100, height: 750)
                .opacity(0).allowsHitTesting(false).accessibilityHidden(true)
        }
        .capturableSheet(isPresented: $details, onDismiss: {
            if phase == .browser && !saving { fullPage = false }
        }) { panel }
    }

    var body: some View {
        Group {
            if inline { status } else { panel }
        }
        .capturableSheet(isPresented: Binding(get: { compact && !details && (phase == .challenge || phase == .browser) },
                                              set: { if !$0 && compact { fullPage = true } }), onDismiss: {
            if openAfterApproval && inline && browserVisible { details = true }
            openAfterApproval = false
        }) {
            VStack(spacing: 10) {
                Label("DAB SecurePlus", systemImage: "lock.shield").appFont(.headline)
                Text("b2b.dab-bank.de").foregroundStyle(.secondary)
                Text("QR-Code scannen und die TAN im Feld darunter bestätigen.")
                DABBrowser(session: session, approval: true, securePlus: true)
                    .frame(width: 420, height: 470)
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                    .sensitive([.personal, .amounts])
                HStack {
                    Button("Abbrechen") {
                        if let batch { batch.cancel() } else { finish() }
                    }
                    Spacer()
                    Button("DAB-Seite anzeigen") { openAfterApproval = true; fullPage = true }
                }
            }.padding(20).frame(width: 470).interactiveDismissDisabled()
        }
        .onAppear {
            if presentationRevision == nil { presentationRevision = model.vaultRevision }
        }
        .task {
            let owner = model
            if presentationRevision == nil { presentationRevision = owner.vaultRevision }
            let original = owner.pinVault()
            if let connection {
                guard let original else { return }
                let id = connection.id
                do {
                    incarnation = try await original.run { try $0.dabSyncIncarnation(connectionId: id) }
                    guard owner.isCurrent(original), !Task.isCancelled else { return }
                } catch is CancellationError {
                    return
                } catch {
                    guard owner.isCurrent(original), !Task.isCancelled else { return }
                    accountProgress.finishBatch(success: false)
                    notice = String(localized: "DAB-Abruf unvollständig. Bitte Zugang prüfen.")
                    phase = .result
                    return
                }
            }
            session.start { [weak owner, connection] in
                guard let model = owner, let original, model.isCurrent(original) else { return false }
                if let connection { return model.bankingGate(for: connection) == nil }
                return model.bankingGate(forNew: .dab) == nil
            }
            if session.permitted { await prepareQuick() }
        }
        .onChange(of: blocked, initial: true) { _, blocked in
            guard blocked else { return }
            quickTask?.cancel()
            batch?.cancel()
            session.stop()
            if accountProgress.deferCloseIfCommitting() { return }
            if !synced && !allExcluded { accountProgress.finishBatch(success: false) }
            finish()
        }
        .task(id: phase) { await watchManualLogin() }
        .onDisappear {
            // Escape/window dismissal must not leave the old run waiting.
            // Never terminalize a login from a different, newly opened vault.
            finishLogin()
            session.stop()
            quickTask?.cancel()
            batch?.cancel()
            pendingAccess = nil
            access = ""
            identifier = ""
        }
    }

    private var panel: some View {
        VStack {
            Text("DAB BNP Paribas · b2b.dab-bank.de")
            if let connection {
                Text(verbatim: connection.loginName.isEmpty ? connection.displayName : connection.loginName)
                    .appFont(.headline).sensitive()
            }
            if compact {
                Text("Warte auf die Freigabe im SecurePlus-Fenster …").appFont(.headline)
            } else {
                Text(connection == nil ? String(localized: "Die gewünschte Übersicht öffnen.") : String(localized: "Mit SecurePlus anmelden und alle Konten und Depots abrufen. Sammelabruf für die letzten 30 Tage. Der Einzelabruf verwendet den angezeigten Zeitraum."))
            }
            DABBrowser(session: session, approval: inline).sensitive([.personal, .amounts])
                .opacity(browserVisible && !compact ? 1 : 0)
                .allowsHitTesting(browserVisible && !navigating)
                .accessibilityHidden(!browserVisible)
                .overlay { if !browserVisible { quickPanel } }
            if !session.total.isEmpty {
                VStack(alignment: .leading) {
                    Text("Depotvorschau · \(session.holdings.count) Positionen · \(session.total) · nicht gespeichert")
                    if session.holdings.count > 100 {
                        Text("Die Vorschau zeigt die ersten 100 Positionen. Der Abruf bleibt vollständig.")
                            .appFont(.caption).foregroundStyle(Theme.secondary)
                    }
                    ScrollView([.horizontal, .vertical]) {
                        Grid(alignment: .leading) {
                            GridRow {
                                ForEach([String(localized: "Bezeichnung"), "WKN", String(localized: "Stück / Nominal"), String(localized: "Gattung"), String(localized: "Datum"), String(localized: "Kaufkurs"), String(localized: "Einstand"), String(localized: "Kaufwährung"), String(localized: "Kurs"), String(localized: "Kurswährung"), String(localized: "Wert EUR"), String(localized: "G/V EUR"), String(localized: "G/V %")], id: \.self) { label in
                                    Text(verbatim: label).bold()
                                }
                            }
                            ForEach(session.holdings.indices.prefix(100), id: \.self) { i in
                                GridRow {
                                    ForEach(0..<13, id: \.self) { j in
                                        Text(verbatim: session.holdings[i][j])
                                    }
                                }
                            }
                        }
                    }.frame(height: 155)
                }.sensitive([.personal, .amounts])
            }
            if connection != nil {
                if !keyHint.isEmpty { Text(verbatim:keyHint) }
                if browserVisible && !saving { Text("„Alle synchronisieren“ startet den Sammelabruf. Mit „Auswahl synchronisieren“ übernimmst du nur die geöffnete Übersicht.") }
                if browserVisible && !layoutHint.isEmpty { Text(verbatim: layoutHint) }
                if browserVisible && !compact && !notice.isEmpty { Text(verbatim: notice).sensitive() }
            }
            if let hint = session.depotHint {
                Text(verbatim: hint).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
            } else if session.failed {
                Text("Tabelle unvollständig oder Summe nicht bestätigt. Es wurden keine Daten übernommen.")
            }
            HStack {
                Button(synced ? String(localized: "Fertig") : String(localized: "Abbrechen")) { finish() }.disabled(saving)
                Spacer()
                if !remembered && profile != nil && phase == .browser && !saving && !synced {
                    Button("Schnellabruf einrichten") { phase = .setup }
                }
                if remembered && !saving && phase != .checking && phase != .signingIn {
                    Button("Gespeicherte Anmeldung löschen") { forgetQuick() }
                }
                if batch != nil {
                    if phase == .challenge {
                        if compact {
                            Button("Vollständige DAB-Seite anzeigen") { fullPage = true }
                        } else {
                            Button("Freigabe abgeschlossen") { checkApproval = true }
                                .buttonStyle(.borderedProminent)
                                .disabled(checkApproval)
                        }
                    }
                    Button("Abruf stoppen") { batch?.cancel() }
                } else if phase == .result {
                    if connection == nil || incarnation != nil {
                        Button("DAB-Seite anzeigen") { phase = .browser }
                    }
                } else if browserVisible {
                Button("Depotvorschau prüfen") { session.readDepot() }
                    .disabled(session.reading)
                if connection != nil {
                    Button("Alle synchronisieren") { manualSelectionOnly = false; confirmManual = true }
                        .disabled(saving || session.reading)
                        .buttonStyle(.borderedProminent)
                    Button("Auswahl synchronisieren") { confirmVisibleProduct() }
                        .disabled(saving || session.reading)
                } else {
                Button("Sichtbare Umsätze prüfen") {
                    session.depotHint = nil
                    let web = session.web
                    guard session.permitted, DABTable.allowed(web.url), !web.isLoading else { session.failed = true; return }
                    let source = web.url
                    session.reading = true
                    web.evaluateJavaScript(DABTable.script, in: nil, in: .defaultClient) { result in
                        session.reading = false
                        guard session.permitted, web.url == source, !web.isLoading else { return }
                        guard case .success(let value) = result, let rows = value as? [[String]],
                              let currency = DABTable.cashCurrency(rows), let booked = DABTable.bookings(rows),
                              let data = DABTable.csv(booked, currency: currency) else { session.failed = true; return }
                        accept(data)
                        dismiss()
                    }
                }.disabled(session.reading)
                }
            }
            }
        }.padding().frame(minWidth: 900, minHeight: 620)
        .interactiveDismissDisabled(saving)
        .confirmationDialog("DAB-Zugang bestätigen", isPresented: $confirmManual, titleVisibility: .visible) {
            Button("Zugang bestätigen und abrufen") {
                if manualSelectionOnly { syncVisible() }
                else { syncAll(manualLogin: true) }
            }
            Button("Abbrechen", role: .cancel) {}
        } message: {
            if manualSelectionOnly, let ref = manualSelectionRef {
                Text("Ausgewähltes Konto/Depot · Endziffern \(redaction.masking(String(ref.suffix(4))))")
            }
            if let suffix = rememberedAccessSuffix {
                Text("Gespeicherte Zugangsnummer endet auf \(redaction.masking(suffix)). Bitte mit der Anmeldung bei der Bank vergleichen.")
            }
            Text("Bitte bestätige, dass du bei der DAB den hier ausgewählten Zugang verwendest. GiroCrab kann den Bankbenutzer bei einer manuellen Anmeldung nicht automatisch prüfen.")
        }
    }
}
#endif
