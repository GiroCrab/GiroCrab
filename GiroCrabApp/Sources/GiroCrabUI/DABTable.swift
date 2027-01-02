#if os(macOS)
import Foundation

// Read-only parsing of DAB trading-center pages. No navigation or bank requests.
enum DABTable {
    static func productRef(_ reference: String) -> String? {
        let parts = reference.split(separator: ":")
        guard let kind = parts.first, let number = parts.last,
              String(number).range(of: #"^[0-9]{6,16}$"#, options: .regularExpression) != nil,
              (kind == "depot" && parts.count == 2) ||
              (kind == "cash" && (parts.count == 2 || parts.count == 3)) else { return nil }
        return "\(kind):\(number)"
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

    static let depotScript = #"""
    (() => {
        if (location.origin !== "https://b2b.dab-bank.de" ||
            !/^\/Tradingcenter\//i.test(location.pathname)) return {error:"D01"};
        function readDAB(root) {
          const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
          const tables = Array.from(root.querySelectorAll("table#depotOverviewTable")).filter(visible);
          if (tables.length !== 1) return {error:"D02"};
          // A hidden row left by an AJAX update is not part of the visible depot.
          const rows = Array.from(tables[0].rows).filter(r => visible(r) && r.cells?.length !== 0);
          const clean = value => (value || "").replace(/[\u200B-\u200D\uFEFF]/g,"").replace(/−/g,"-").replace(/\s+/g," ").trim();
          const text = node => clean(node?.textContent);
          // Values are told apart by their position. A complete list keeps hidden places empty;
          // otherwise hidden leftovers are dropped only if exactly the expected values remain.
          const values = (node, selector, count) => {
            const all = Array.from(node.querySelectorAll(selector)), shown = all.filter(visible);
            if (shown.length === all.length) return all.map(text);
            if (all.length === count) return all.map(el => visible(el) ? text(el) : "");
            return shown.length === count ? shown.map(text) : null;
          };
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
          const allAmounts = Array.from(footer.querySelectorAll(".betrag"));
          let amounts = allAmounts.filter(visible);
          // The full DAB footer spans the first two columns with its label.
          // Its value cell contains market value, absolute gain/loss and percentage.
          // Keep the market-value role even when either optional value is hidden.
          if (footer.cells.length === 4 && footer.cells[0].colSpan === 2) {
            const fields = Array.from(footer.cells[2].querySelectorAll(".betrag"));
            if (fields.length !== 3 || allAmounts.length !== 3 || !visible(fields[0])) return {error:"D05"};
            amounts = [fields[0]];
          }
          if (amounts.length !== 1) return {error:"D05"};
          const total = clean(amounts[0].innerText);
          if (!/ EUR$/.test(total)) return {error:"D05"};
          const target = cents(total.slice(0,-4));
          if (target === null) return {error:"D05"};
          const result = [], seen = new Set();
          let sum = 0;
          for (const row of rows.slice(1)) {
            const line = result.length + 1;
            if (row.cells.length < 4) return {error:"D06",line};
            const [stock,buy,quote,value] = row.cells;
            const titles = values(stock,".bestand_cols .link_pfeil",1), links = values(stock,".bestand_cols a",1);
            const ids = values(stock,".bestand_cols .bez",2), dates = values(buy,".inakt",3), buys = values(buy,".betrag",2);
            const currencies = values(quote,".inakt",1), sums = values(value,".betrag",3);
            // The rendered text of a visible parent excludes hidden quote descendants.
            const quoteValues = selector => Array.from(quote.querySelectorAll(selector)).filter(visible)
              .map(el => clean(el.innerText)).filter(Boolean);
            const strong = quoteValues(".betrag strong"), prices = strong.length ? strong : quoteValues(".betrag");
            if ([ids,dates,buys,currencies,sums].includes(null) || prices.length > 1) return {error:"D06",line};
            const name = titles?.[0] || links?.[0];
            const [wkn,units] = ids;
            const holding = (units || "").match(/^(.+?) (Stück|EUR)$/);
            const [costCurrency,date,kind] = dates;
            const [entry,cost] = buys;
            const [currency] = currencies;
            const price = prices[0];
            const [amount,profit,percent] = sums;
            const amountCents = cents(amount || "");
            if (!name || name.length > 512 || !/^[A-Z0-9]{6}$/.test(wkn || "")) return {error:"D07",line};
            if (seen.has(wkn)) return {error:"D08",line};
            if (!holding || !number.test(holding[1]) ||
                !(Number(holding[1].replace(/\./g,"").replace(",",".")) > 0)) return {error:"D09",line};
            const nominal = holding[2] === "EUR";
            if (nominal && (kind !== "Anleihe" || currency !== "EUR" || !number.test(price || ""))) return {error:"D09",line};
            const quantity = nominal ? units : holding[1];
            if (amountCents === null || amountCents < 0) return {error:"D10",line};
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

    // Identify the selected account or depot only from one visible table.
    static let snapshotScript = #"""
        (() => {
          if (location.origin !== "https://b2b.dab-bank.de" || !/^\/Tradingcenter\//i.test(location.pathname)) return null;
          const visible = el => el.getClientRects().length && getComputedStyle(el).visibility === "visible";
          const depotTables = Array.from(document.querySelectorAll("table#depotOverviewTable")).filter(visible);
          const cashTables = Array.from(document.querySelectorAll("table")).filter(t=>visible(t) &&
            /^Saldo\s+per\s/i.test(Array.from(t.rows).find(visible)?.cells?.[0]?.innerText?.trim() || ""));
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
      let match = null;
      for (const table of document.querySelectorAll("table")) {
        if (!visible(table)) continue;
        const rows = Array.from(table.rows).filter(visible);
        if (!/^Saldo\s+per\s/i.test(rows[0]?.cells[0]?.innerText.trim() || "")) continue;
        if (match) return null;
        match = rows;
      }
      // An oversized visible candidate still proves ambiguity. The extraction
      // bound applies only to the rows of the single selected table.
      if (!match || match.length > 5003) return null;
      return match.map((row,index) => Array.from(row.cells, (cell,i) =>
        i === 4 && index !== 1 ? "" : cell.innerText.trim()));
    })()
    """#
}
#endif
