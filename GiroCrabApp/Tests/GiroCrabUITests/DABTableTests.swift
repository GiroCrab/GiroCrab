#if os(macOS)
import XCTest
import Foundation
import JavaScriptCore
@testable import GiroCrabUI

// Synthetic fixtures only. No account, network access or WebKit session required.
final class DABTableTests: XCTestCase {
    func testProductReferences() {
        let cash = DABTable.productRef("cash:000000001234")
        XCTAssertEqual(cash, "cash:000000001234")
        XCTAssertEqual(cash, DABTable.productRef("cash:USD:000000001234"))
        XCTAssertNil(DABTable.productRef("unrelated:000000001234"))
        XCTAssertEqual(DABTable.productRef("depot:000000009876"), "depot:000000009876")
        XCTAssertNil(DABTable.productRef("cash:12345"))
    }

    func testAllowedOrigin() {
        XCTAssertTrue(DABTable.allowed(URL(string: "https://b2b.dab-bank.de/Tradingcenter/")))
        XCTAssertTrue(DABTable.allowed(URL(string: "https://b2b.dab-bank.de:443/Tradingcenter/")))
        XCTAssertFalse(DABTable.allowed(URL(string: "http://b2b.dab-bank.de/Tradingcenter/")))
        XCTAssertFalse(DABTable.allowed(URL(string: "https://b2b.dab-bank.de:444/")))
        XCTAssertFalse(DABTable.allowed(URL(string: "https://b2b.dab-bank.de.invalid.example/")))
        XCTAssertFalse(DABTable.allowed(URL(string: "https://example@b2b.dab-bank.de/")))
        XCTAssertFalse(DABTable.allowed(nil))
    }

    func testSelectedProductRequiresRealPayload() {
        let number = "000000001234"
        XCTAssertNil(DABTable.selectedProductRef(["number":number,"cash":NSNull()]))
        XCTAssertNil(DABTable.selectedProductRef(["number":number,"depot":NSNull()]))
        XCTAssertNil(DABTable.selectedProductRef(["number":number,"depot":["error":"D01"]]))
        let depot: [String:Any] = ["positions":[[String]](),"total":"0,00 EUR"]
        XCTAssertEqual(DABTable.selectedProductRef(["number":number,"cash":NSNull(),"depot":depot]), "depot:" + number)
        let cash = [["Saldo per 09.01.2026","12,34","EUR"],["Buchungssaldo per 01.01.2026","12,34","EUR"]]
        XCTAssertEqual(DABTable.selectedProductRef(["number":number,"cash":cash,"depot":NSNull()]), "cash:" + number)
        XCTAssertNil(DABTable.selectedProductRef(["number":number,"cash":cash,"depot":depot]))
    }

    func testBalancesAndCurrencies() throws {
        let header = ["Buchungstag Valuta","Buchungstext Auftraggeber / Empfänger","Verwendungszweck","Betrag in EUR","Aktion"]
        let top = ["Saldo per 09.01.2026","1.124,56","EUR"]
        let bottom = ["Buchungssaldo per 01.01.2026","-100,00","EUR"]
        let a = ["08.01.2026\n09.01.2026","Ertrag\nTest AG","Text; Test","1.234,56",""]
        let b = ["07.01.2026\n07.01.2026","Entgelt","Test","−10,00",""]
        let fixture = [top,header,a,b,bottom]
        let expected = try XCTUnwrap(DABTable.bookings(fixture))
        XCTAssertEqual(expected, [
            ["08.01.2026","1.234,56","Text; Test","09.01.2026","Test AG","Ertrag"],
            ["07.01.2026","−10,00","Test","07.01.2026","","Entgelt"]
        ])
        func fxFixture(_ code: String) -> [[String]] {
            fixture.map { $0.map { $0.replacingOccurrences(of:"EUR",with:code) } }
        }
        for code in ["CHF","USD","GBP","CAD","EUR"] {
            let foreign = fxFixture(code)
            XCTAssertTrue(DABTable.cashCurrency(foreign) == code)
            let booked = DABTable.bookings(foreign)!
            XCTAssertTrue(booked == expected)
            var mismatch = foreign
            mismatch[1][3] = "Betrag in NZD"
            XCTAssertTrue(DABTable.bookings(mismatch) == nil)
        }
        XCTAssertTrue(DABTable.bookings(fxFixture("ZZZ")) == nil)

        for code in ["EUR","CHF","USD"] {
            let end = ["Saldo per 09.01.2026","12,34",code]
            let start = ["Buchungssaldo per 01.01.2026","12,34",code]
            let head = fxFixture(code)[1]
            for example in [[end,head,start],[end,head,["Keine Umsätze vorhanden."],start],[end,["Für den gewählten Zeitraum liegen keine Buchungen vor."],start],[end,start]] {
                XCTAssertTrue(DABTable.bookings(example)?.isEmpty == true)
                XCTAssertTrue(DABTable.cashCurrency(DABTable.cashTable(example)) == code)
            }
            XCTAssertTrue(DABTable.bookings([end,head,["Umsätze konnten nicht geladen werden"],start]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head,["Buchungssaldo per 01.01.2026","12,33",code]]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head,["Buchungssaldo per 01.01.2026","12,34","GBP"]]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head]) == nil)
        }
    }

    func testCashPageReadsVisibleRowsAndIgnoresActionCells() {
        let js = JSContext()!
        js.evaluateScript("""
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/Konto/Kontouebersicht/"};
        const getComputedStyle=e=>({visibility:e.hidden?"hidden":"visible"});
        const show=extra=>({...extra,getClientRects:()=>[1],hidden:false});
        const cell=innerText=>({innerText});
        const row=values=>show({cells:values.map(cell)});
        const hidden=row(["ignored"]);
        hidden.hidden=true;
        const table=show({rows:[
          row(["Saldo per 09.01.2026","12,34","EUR"]),
          row(["Buchungstag Valuta","Buchungstext Auftraggeber / Empfänger","Verwendungszweck","Betrag in EUR","Aktion"]),
          row(["08.01.2026","Ertrag","Beispiel","12,34","not part of booking"]),
          hidden,
          row(["Buchungssaldo per 01.01.2026","0,00","EUR"])
        ]});
        const tables=[table];
        const document={querySelectorAll:s=>s==="table"?tables:[]};
        """)
        func rows() -> [[String]]? {
            js.evaluateScript(DABTable.script)?.toArray() as? [[String]]
        }
        let result = rows()
        XCTAssertEqual(result?.count, 4)
        XCTAssertEqual(result?[1][4], "Aktion")
        XCTAssertEqual(result?[2][4], "")

        // Hidden rows do not consume the 5,003-row allowance.
        js.evaluateScript("table.rows.splice(3,0,...Array(5000).fill(hidden))")
        XCTAssertEqual(rows(), result)
        js.evaluateScript("table.rows.splice(3,5000)")

        // A visible second candidate is ambiguous even if too large to read.
        js.evaluateScript("const oversized=show({rows:[table.rows[0],...Array(5003).fill(table.rows[2])]});tables.push(oversized)")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("tables.reverse()")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("tables.pop()")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("oversized.rows.pop()")
        XCTAssertEqual(rows()?.count, 5003)
        js.evaluateScript("tables[0]=table")

        js.evaluateScript("tables.push(table)")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("tables.pop();table.hidden=true")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("table.hidden=false;location.pathname='/Other/'")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
        js.evaluateScript("location.pathname='/Tradingcenter/';location.origin='https://invalid.example'")
        XCTAssertTrue(js.evaluateScript(DABTable.script)!.isNull)
    }

    func testSnapshotUsesOnlyVisibleProductTables() {
        let js = JSContext()!
        js.evaluateScript("""
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/Konto/Kontouebersicht/"};
        const getComputedStyle=e=>({visibility:e.hidden?"hidden":"visible"});
        const show=(extra={})=>({...extra,getClientRects:()=>[1],hidden:false});
        const cell=innerText=>({innerText});
        const hiddenHeading=show({cells:["previous heading"].map(cell)});
        hiddenHeading.hidden=true;
        const cash=show({rows:[
          hiddenHeading,
          show({cells:["Saldo per 01.03.2026","0,00","EUR"].map(cell)}),
          show({cells:["Buchungssaldo per 01.02.2026","0,00","EUR"].map(cell)})
        ]});
        const depot=show({rows:[]});
        depot.hidden=true;
        const cashSelector=show({id:"accountNo:selectedItem",textContent:"000000001234"});
        const depotSelector=show({id:"secAccountNo:selectedItem",textContent:"000000005678"});
        depotSelector.hidden=true;
        const document={querySelectorAll:s=>s==="table#depotOverviewTable"?[depot]:
            s==="table"?[cash,depot]:[cashSelector,depotSelector]};
        """)
        func result() -> [AnyHashable:Any]? {
            js.evaluateScript(DABTable.snapshotScript)?.toDictionary()
        }
        XCTAssertEqual(result()?["number"] as? String, "000000001234")
        let expected = [
            ["Saldo per 01.03.2026","0,00","EUR"],
            ["Buchungssaldo per 01.02.2026","0,00","EUR"]
        ]
        XCTAssertEqual(result()?["cash"] as? [[String]], expected)
        js.evaluateScript("cash.rows.unshift(...Array(5001).fill(hiddenHeading))")
        XCTAssertEqual(result()?["cash"] as? [[String]], expected)
        js.evaluateScript("depot.hidden=false")
        XCTAssertTrue(js.evaluateScript(DABTable.snapshotScript)!.isNull)
        js.evaluateScript("cash.hidden=true;cashSelector.hidden=true;depotSelector.hidden=false")
        XCTAssertEqual(result()?["number"] as? String, "000000005678")
        XCTAssertEqual((result()?["depot"] as? [String:Any])?["error"] as? String, "D03")
        js.evaluateScript("depot.hidden=true")
        XCTAssertTrue(js.evaluateScript(DABTable.snapshotScript)!.isNull)
    }

    func testPortfolio() throws {
        let depot = JSContext()!
        depot.evaluateScript("""
        const location = {origin:"https://b2b.dab-bank.de", pathname:"/Tradingcenter/Depot/Depotuebersicht/index.xhtml"};
        const node = textContent => ({textContent,innerText:textContent,getClientRects:()=>[1],hidden:false});
        const make = v => typeof v === "object" ? v : node(v);
        const ghost = t => ({...node(t),hidden:true});
        const cell = map => ({querySelectorAll:s=>(map[s]||[]).map(make),querySelector:s=>make((map[s]||[])[0])});
        const show=el=>({...el,getClientRects:()=>[1],hidden:false});
        const pos = (id,amount,ccy,units="10 Stück",kind="Aktie") => show({classList:{contains:()=>false},cells:[
         cell({".bestand_cols .link_pfeil":["Beispiel AG"],".bestand_cols .bez":[id,units]}),
         cell({".inakt":[ccy,"01.01.2020",kind],".betrag":["10,50","105,00"]}),
         cell({".inakt":[ccy],".betrag strong":["14,00"]}),
         cell({".betrag":[amount,"+35,00","+33,33%"]}), {}]});
        const footer = show({classList:{contains:s=>s==="saldo_btm"},cells:[node("Summe in Wertpapierart (Alle):")],querySelectorAll:s=>[node("240,00 EUR")]});
        const rows=[show({querySelector:()=>true}),pos("TEST01","140,00","EUR"),pos("TEST02","100,00","CAD"),footer];
        const getComputedStyle = el => ({visibility:el.hidden ? "hidden" : "visible"});
        const table = {rows,getClientRects:()=>[1],hidden:false};
        const document={querySelectorAll:()=>[table]};
        """)
        func snapshot() -> [[String]]? {
            (depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["positions"] as? [[String]])
        }
        let positions = snapshot()!
        XCTAssertTrue(positions.count == 2 && positions[1][9] == "CAD" && positions[1][10] == "100,00")

        // Reconcile against exactly one displayed total, never a hidden first match.
        depot.evaluateScript("const hiddenTotal=node('240,00 EUR');hiddenTotal.hidden=true;footer.querySelectorAll=()=>[hiddenTotal,node('240,01 EUR')]")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D12")
        depot.evaluateScript("footer.querySelectorAll=()=>[hiddenTotal]")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D05")
        depot.evaluateScript("footer.querySelectorAll=()=>[node('240,00 EUR'),node('240,00 EUR')]")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D05")
        depot.evaluateScript("hiddenTotal.textContent='240,01 EUR';footer.querySelectorAll=()=>[hiddenTotal,node('240,00 EUR')]")
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("hiddenTotal.getClientRects=()=>[];hiddenTotal.hidden=false")
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("footer.querySelectorAll=()=>[node('240,00 EUR')]")

        // The bank's full footer has a two-column label and three value fields:
        // market value, absolute gain/loss and percentage, in that order.
        depot.evaluateScript("""
        const footerLabel=footer.cells[0];
        const fullFooter = fields => {
          footer.cells=[{...footerLabel,colSpan:2},{},cell({".betrag":fields}),{}];
          footer.querySelectorAll=()=>fields.map(make);
        };
        fullFooter(["240,00 EUR","+70,00 EUR","+33,33%"]);
        """)
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("fullFooter([ghost('240,00 EUR'),'240,00 EUR','+33,33%'])")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D05")
        depot.evaluateScript("""
        fullFooter([{...node("240,00 EUR"),innerText:""},"240,00 EUR","+33,33%"]);
        """)
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D05")
        depot.evaluateScript("fullFooter(['240,00 EUR',ghost('+70,00 EUR'),ghost('+33,33%')])")
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("fullFooter(['240,01 EUR','240,00 EUR','+33,33%'])")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D12")
        depot.evaluateScript("fullFooter(['240,00 EUR','240,00 EUR','+70,00 EUR','+33,33%'])")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D05")
        depot.evaluateScript("footer.cells=[footerLabel];footer.querySelectorAll=()=>[node('240,00 EUR')]")

        // Hidden stale rows neither add a zero position nor duplicate a WKN.
        depot.evaluateScript("rows.splice(1,0,pos('STALE1','0,00','EUR'));rows[1].hidden=true")
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("rows[1]=pos('TEST01','0,00','EUR');rows[1].hidden=true")
        XCTAssertEqual(snapshot(), positions)
        // If the displayed total is not the sum of the visible positions,
        // refuse to import rather than reconstructing it with hidden rows.
        depot.evaluateScript("rows[1]=pos('STALE1','0,01','EUR');rows[1].hidden=true;footer.querySelectorAll=()=>[node('240,01 EUR')]")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D12")
        depot.evaluateScript("rows.splice(1,1);footer.querySelectorAll=()=>[node('240,00 EUR')]")

        // Hidden fields inside a visible row never replace or complete the shown values.
        depot.evaluateScript("""
        rows[1]=pos('TEST01','140,00','EUR');
        rows[1].cells[0]=cell({".bestand_cols .link_pfeil":[ghost("Alt AG"),"Beispiel AG"],
          ".bestand_cols .bez":[ghost("OLD001"),ghost("20 Stück"),"TEST01","10 Stück"]});
        """)
        XCTAssertEqual(snapshot(), positions)
        depot.evaluateScript("rows[1].cells[3]=cell({'.betrag':[ghost('140,00'),'140,01','+35,00','+33,33%']})")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D12")
        depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR')")

        // A hidden value keeps its place: later values never move into its role.
        func amounts(_ list: String) {
            depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR');rows[1].cells[3]=cell({'.betrag':\(list)})")
        }
        func error() -> String? { depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String }
        amounts("['140,00',ghost('+35,00'),'+33,33%']")
        XCTAssertEqual(snapshot()?[0][11], "—")
        XCTAssertEqual(snapshot()?[0][12], "+33,33%")
        // Hidden market value: the profit must not stand in for it, although the total would match.
        amounts("[ghost('140,00'),'100,00','+33,33%']")
        depot.evaluateScript("footer.querySelectorAll=()=>[node('200,00 EUR')]")
        XCTAssertEqual(error(), "D10")
        // Neither all roles nor all visible: nobody can tell which value is which.
        amounts("[ghost('1,00'),ghost('140,00'),'140,00','+33,33%']")
        XCTAssertEqual(error(), "D06")
        depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR');footer.querySelectorAll=()=>[node('240,00 EUR')]")

        // The balances reconcile even with invalid quantities, so validate
        // the holding itself, for shares as well as EUR nominal bonds.
        for units in ["0 Stück","-10 Stück","0,000 Stück","-0,1 Stück"] {
            depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR','\(units)')")
            XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D09")
        }
        for units in ["0 EUR","-1.000 EUR","0,000 EUR","-0,1 EUR"] {
            depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR','\(units)','Anleihe')")
            XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D09")
        }
        depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR','0,00000001 Stück')")
        XCTAssertEqual(snapshot()?[0][2], "0,00000001")

        // A negative position value must not be offset by other holdings.
        depot.evaluateScript("rows[1]=pos('TEST01','-1,00','EUR');footer.querySelectorAll=()=>[node('99,00 EUR')]")
        XCTAssertEqual(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String, "D10")
        depot.evaluateScript("rows[1]=pos('TEST01','0,00','EUR');footer.querySelectorAll=()=>[node('100,00 EUR')]")
        XCTAssertEqual(snapshot()?[0][10], "0,00")
        depot.evaluateScript("rows[1]=pos('TEST01','140,00','EUR');footer.querySelectorAll=()=>[node('240,00 EUR')]")

        for change in ["rows[2]=pos('TEST02','100,01','CAD')","rows[2]=pos('TEST01','100,00','CAD')","rows[2]=pos('TEST02','100,00','CAD');rows.pop()","rows.push(footer);location.origin='https://invalid.example'"] {
            depot.evaluateScript(change)
            XCTAssertTrue(snapshot() == nil)
        }

        depot.evaluateScript("location.origin='https://b2b.dab-bank.de'")

        depot.evaluateScript("""
        const nominalTest = (units,kind) => {
          rows[1]=pos('BOND01','140,00','EUR');
          rows[1].cells[0]=cell({".bestand_cols .link_pfeil":["Test bond"],".bestand_cols .bez":["BOND01",units]});
          rows[1].cells[1]=cell({".inakt":["EUR","01.01.2020",kind],".betrag":["20,00","200,00"]});
        };
        nominalTest('1.000 EUR','Anleihe');
        """)
        XCTAssertTrue(snapshot()?[0][2] == "1.000 EUR" && snapshot()?[1][2] == "10")

        // A visible plain quote remains usable when old bold quotes are hidden.
        let nominalPositions = snapshot()
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00")],".betrag":["14,00"]});
        """)
        XCTAssertEqual(snapshot(), nominalPositions)
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00"),ghost("98,00")],".betrag":["14,00"]});
        """)
        XCTAssertEqual(snapshot(), nominalPositions)
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":["14,00"],".betrag":["99,00"]});
        """)
        XCTAssertEqual(snapshot(), nominalPositions)
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00")],".betrag":[ghost("14,00")]});
        """)
        XCTAssertEqual(error(), "D09")

        // A visible wrapper may contain hidden text that is absent from innerText.
        depot.evaluateScript("""
        const hiddenWrapper = {...node("99,00"),innerText:""};
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00")],".betrag":[hiddenWrapper,"14,00"]});
        """)
        XCTAssertEqual(snapshot(), nominalPositions)
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00")],".betrag":[hiddenWrapper]});
        """)
        XCTAssertEqual(error(), "D09")
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":[ghost("99,00")],
          ".betrag":[{...node("99,0014,00"),innerText:"14,00"}]});
        """)
        XCTAssertEqual(snapshot(), nominalPositions)
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag":["99,00","14,00"]});
        """)
        XCTAssertEqual(error(), "D06")
        depot.evaluateScript("""
        rows[1].cells[2]=cell({".inakt":["EUR"],".betrag strong":["99,00","14,00"]});
        """)
        XCTAssertEqual(error(), "D06")
        depot.evaluateScript("nominalTest('1.000 EUR','Anleihe')")
        for change in ["nominalTest('10 EUR','Aktie')","nominalTest('10 USD','Anleihe')","nominalTest('10.00 EUR','Anleihe')"] {
            depot.evaluateScript(change)
            XCTAssertTrue(depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["error"] as? String == "D09")
        }

        // An explicitly empty, reconciled inventory is valid; a nonzero or
        // missing total still cannot erase already stored holdings.
        depot.evaluateScript("rows.splice(1,rows.length-1,footer);footer.querySelectorAll=()=>[node('0,00 EUR')]")
        XCTAssertTrue(snapshot()?.isEmpty == true)
        depot.evaluateScript("footer.querySelectorAll=()=>[node('1,00 EUR')]")
        XCTAssertNil(snapshot())
        depot.evaluateScript("rows.pop()")
        XCTAssertNil(snapshot())
    }
}
#endif
