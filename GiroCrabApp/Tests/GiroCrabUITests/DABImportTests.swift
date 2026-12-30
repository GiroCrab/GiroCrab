#if os(macOS)
import XCTest
import GiroCrabCore
import AppKit
import Security
import JavaScriptCore
import PDFKit
@testable import GiroCrabUI

// Synthetic fixtures only. No account, network access or WebKit session required.
final class DABImportTests: XCTestCase {
    func testBatchBudgetDoesNotDependOnWallClock() {
        let start = ContinuousClock().now
        let budget = DABBatchBudget(start: start, limit: .seconds(2))
        XCTAssertNoThrow(try budget.check(now: start))
        XCTAssertNoThrow(try budget.check(now: start.advanced(by: .milliseconds(1999))))
        XCTAssertThrowsError(try budget.check(now: start.advanced(by: .seconds(2)))) { error in
            XCTAssertTrue(error is DABBatchBudget.Expired)
        }
    }

    func testBatchRequiresKnownProductButSupportsInitialSetup() {
        let cash = DABTable.productRef("cash:000000001234")
        XCTAssertEqual(cash, DABTable.productRef("cash:USD:000000001234"))
        XCTAssertNil(DABTable.productRef("unrelated:000000001234"))
        let known = Set([cash!, "depot:000000009876"])
        func choice(_ ref: String, pending: Bool) -> ConnectionAccountChoice {
            ConnectionAccountChoice(accountRef: ref, name: ref, number: "", owner: "", enabled: true, pending: pending, existingConnection: "")
        }
        let pending = [choice("cash:000000001234", pending: true)]
        let invalid = [choice("unknown", pending: false)]
        XCTAssertNil(DABTable.knownProducts([]))
        XCTAssertEqual(DABTable.knownProducts(pending), Set<String>())
        XCTAssertEqual(DABTable.knownProducts(invalid), Set<String>())
        XCTAssertTrue(DABTable.scopeAllows(DABTable.knownProducts([]), "cash", "000000005678"))
        XCTAssertFalse(DABTable.scopeAllows(DABTable.knownProducts(pending), "cash", "000000005678"))
        XCTAssertFalse(DABTable.scopeAllows(DABTable.knownProducts(pending), "cash", "000000001234"))
        XCTAssertFalse(DABTable.scopeAllows(DABTable.knownProducts(invalid), "cash", "000000005678"))
        XCTAssertEqual(DABTable.knownProducts(pending + [choice("depot:000000009876", pending: false)]), Set(["depot:000000009876"]))
        XCTAssertTrue(DABTable.scopeAllows(known, "cash", "000000001234"))
        XCTAssertTrue(DABTable.scopeAllows(known, "depot", "000000009876"))
        XCTAssertFalse(DABTable.scopeAllows(known, "depot", "000000001234"))
        XCTAssertFalse(DABTable.scopeAllows(known, "cash", "000000005678"))
        // A successful quick login for a different bank access would expose
        // only these unrelated products, neither of which may be captured.
        XCTAssertFalse(DABTable.scopeAllows(known, "cash", "000000001111"))
        XCTAssertFalse(DABTable.scopeAllows(known, "depot", "000000002222"))
    }

    func testSelectedRetryDoesNotClearBatchFailure() {
        var progress = DABAccountProgress()
        XCTAssertEqual(progress.result, .idle)
        progress.finishSelection(success: false)
        XCTAssertEqual(progress.result, .incomplete)
        progress.finishSelection(success: true)
        XCTAssertEqual(progress.result, .complete)
        progress.beginBatch()
        progress.finishBatch(success: false)
        progress.finishSelection(success: false)
        progress.finishSelection(success: true)
        XCTAssertEqual(progress.result, .incomplete)
        progress.beginBatch()
        progress.finishBatch(success: true)
        XCTAssertEqual(progress.result, .complete)
    }

    func testFailedDocumentFetchPreventsSuccessfulRun() {
        var progress = DABAccountProgress()
        progress.beginBatch()
        progress.finishBatch(success: true)
        XCTAssertTrue(progress.isComplete) // documents disabled
        progress.finishDocuments(success: false, message: "P25")
        XCTAssertFalse(progress.isComplete)
        XCTAssertEqual(progress.documentFailure, "P25")
        progress.finishSelection(success: true)
        XCTAssertFalse(progress.isComplete) // selecting an account does not retry the documents
        progress.finishDocuments(success: true, message: "")
        XCTAssertTrue(progress.isComplete)
        XCTAssertNil(progress.documentFailure)
    }

    func testSelectedSuccessIsNotACompleteRun() {
        var progress = DABAccountProgress()
        XCTAssertEqual(progress.result(requiringBatch: true), .idle)
        progress.finishSelection(success: true)
        XCTAssertEqual(progress.result(requiringBatch: false), .complete)
        XCTAssertEqual(progress.result(requiringBatch: true), .incomplete)
        progress.beginBatch()
        progress.finishBatch(success: true)
        XCTAssertEqual(progress.result(requiringBatch: true), .complete)
    }

    func testPolicyBlockDefersClosingUntilCompletionOutcome() {
        for committed in [false, true] {
            var progress = DABAccountProgress()
            progress.beginBatch()
            XCTAssertFalse(progress.deferCloseIfCommitting())
            progress.beginCompletion()
            XCTAssertTrue(progress.deferCloseIfCommitting())
            XCTAssertEqual(progress.result, .incomplete)
            // Banking permission was revoked during the local completion call.
            progress.endCompletion(success: committed)
            XCTAssertFalse(progress.completionInFlight)
            XCTAssertTrue(progress.closeAfterCompletion)
            XCTAssertEqual(progress.result, committed ? .complete : .incomplete)
            XCTAssertFalse(progress.deferCloseIfCommitting())
        }
    }

    @MainActor
    func testCancellationCannotUndoCommittedBatch() async throws {
        let task = Task { @MainActor in
            var progress = DABAccountProgress()
            progress.beginBatch()
            try await DABAccountProgress.commitBatch {
                // The synchronous core write has committed as cancellation arrives.
                withUnsafeCurrentTask { $0?.cancel() }
            }
            progress.finishBatch(success: true)
            return progress.result(requiringBatch: true)
        }
        let result = try await task.value
        XCTAssertEqual(result, .complete)
        let cancelled = Task { @MainActor in
            withUnsafeCurrentTask { $0?.cancel() }
            try await DABAccountProgress.commitBatch { XCTFail("Cancelled before commit") }
        }
        do {
            try await cancelled.value
            XCTFail("Cancellation before commit must not complete the run")
        } catch is CancellationError {}
    }

    @MainActor
    func testPendingDABLoginIsNotReplacedByBatch() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let dab = BankConnection(id: 891, connector: .dab, displayName: "DAB", loginName: "demo",
                                 bankCode: "", sfSymbol: "banknote", lastSyncUnix: nil, allAccountsArchived: false)
        model.webLoginConnection = dab
        model.requestSyncAll()
        XCTAssertNil(model.syncRun)
        XCTAssertEqual(model.webLoginConnection?.id, dab.id)
        model.cancelAllSync()
    }

    @MainActor
    func testDABLoginUsesNoBrowserSheet() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let dab = BankConnection(id: 891, connector: .dab, displayName: "DAB", loginName: "demo",
                                 bankCode: "", sfSymbol: "banknote", lastSyncUnix: nil, allAccountsArchived: false)
        let other = BankConnection(id: 892, connector: .fnz, displayName: "FNZ", loginName: "demo",
                                   bankCode: "", sfSymbol: "banknote", lastSyncUnix: nil, allAccountsArchived: false)
        let single = browserSheetLogin(model, inRun: false)
        let batch = browserSheetLogin(model, inRun: true)
        model.webLoginConnection = other
        XCTAssertEqual(single.wrappedValue?.id, other.id)
        model.webLoginConnection = dab
        XCTAssertNil(single.wrappedValue)
        single.wrappedValue = nil
        XCTAssertEqual(model.webLoginConnection?.id, dab.id)
        model.syncRun = SyncRun(logins: [(dab.id, "DAB"), (other.id, "FNZ")])
        XCTAssertNil(batch.wrappedValue)
        batch.wrappedValue = nil
        XCTAssertEqual(model.webLoginConnection?.id, dab.id)
        model.webLoginConnection = other
        XCTAssertEqual(batch.wrappedValue?.id, other.id)
        XCTAssertNil(single.wrappedValue)
        model.cancelAllSync()
    }

    @MainActor
    func testIncompleteDABLoginIsRetryable() {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        let dab = BankConnection(id: 891, connector: .dab, displayName: "DAB", loginName: "demo",
                                 bankCode: "", sfSymbol: "banknote", lastSyncUnix: nil, allAccountsArchived: false)
        model.syncRun = SyncRun(logins: [(dab.id, "DAB")])
        model.syncRun?.start(dab.id)
        model.webLoginConnection = dab
        model.webLoginImportedInSyncRun(dab.id, imported: 1)
        model.failDABLogin(dab, message: "P25")
        XCTAssertEqual(model.syncRun?.status(of: dab.id), .failed(message: "P25"))
        XCTAssertNil(model.webLoginConnection)
        XCTAssertEqual(model.syncRun?.failedCount, 1)
        XCTAssertEqual(model.syncRun?.doneCount, 0)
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
        func fxFixture(_ code: String) -> [[String]] {
            fixture.map { $0.map { $0.replacingOccurrences(of:"EUR",with:code) } }
        }
        for code in ["CHF","USD","GBP","CAD","EUR"] {
            let foreign = fxFixture(code)
            XCTAssertTrue(DABTable.cashCurrency(foreign) == code)
            let booked = DABTable.bookings(foreign)!
            XCTAssertTrue(booked == expected)
            XCTAssertTrue(String(decoding:DABTable.csv(booked,currency:code)!,as:UTF8.self).contains("\""+code+"\""))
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
                let csv = try XCTUnwrap(DABTable.csv(try XCTUnwrap(DABTable.bookings(example)), currency: code))
                XCTAssertEqual(String(decoding: csv, as: UTF8.self),
                               "Buchungstag;Betrag;Verwendungszweck;Valuta;Name;Währung;Buchungstext\n")
            }
            XCTAssertTrue(DABTable.bookings([end,head,["Umsätze konnten nicht geladen werden"],start]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head,["Buchungssaldo per 01.01.2026","12,33",code]]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head,["Buchungssaldo per 01.01.2026","12,34","GBP"]]) == nil)
            XCTAssertTrue(DABTable.bookings([end,head]) == nil)
        }

        let dates15 = DABTable.periodDates(ISO8601DateFormatter().date(from: "2026-12-19T13:00:00Z")!)
        XCTAssertTrue(dates15 == ["19.12.2026","19.11.2026","20.11.2026"])
        let end15 = ["Saldo per 19.12.2026","100,00","CHF"]
        let start15 = ["Buchungssaldo per 12.12.2026","100,00","CHF"]
        let empty15 = [end15,fxFixture("CHF")[1],["Keine Aufträge im ausgewählten Zeitraum vorhanden"],start15]
        XCTAssertTrue(DABTable.bookings(empty15)?.isEmpty == true)
        XCTAssertTrue(!DABTable.coversPeriod(empty15,dates15))
        var full15 = empty15
        full15[3][0] = "Buchungssaldo per 19.11.2026"
        XCTAssertTrue(DABTable.coversPeriod(full15,dates15))
        XCTAssertTrue(DABTable.bookings(full15)?.isEmpty == true)
        full15[3][0] = "Buchungssaldo per 20.11.2026"
        XCTAssertTrue(DABTable.coversPeriod(full15,dates15))
        full15[3][0] = "Buchungssaldo per 21.11.2026"
        XCTAssertFalse(DABTable.coversPeriod(full15,dates15))
        full15[3][1] = "99,99"
        XCTAssertTrue(DABTable.bookings(full15) == nil)
    }

    func testSnapshotUsesOnlyVisibleProductTables() {
        let js = JSContext()!
        js.evaluateScript("""
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/Konto/Kontouebersicht/"};
        const getComputedStyle=e=>({visibility:e.hidden?"hidden":"visible"});
        const show=(extra={})=>({...extra,getClientRects:()=>[1],hidden:false});
        const cell=innerText=>({innerText});
        const cash=show({rows:[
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
        XCTAssertNotNil(result()?["cash"] as? [[String]])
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
        const node = textContent => ({textContent});
        const cell = map => ({querySelectorAll:s=>(map[s]||[]).map(node),querySelector:s=>node((map[s]||[])[0])});
        const pos = (id,amount,ccy) => ({classList:{contains:()=>false},cells:[
         cell({".bestand_cols .link_pfeil":["Beispiel AG"],".bestand_cols .bez":[id,"10 Stück"]}),
         cell({".inakt":[ccy,"01.01.2020","Aktie"],".betrag":["10,50","105,00"]}),
         cell({".inakt":[ccy],".betrag strong":["14,00"]}),
         cell({".betrag":[amount,"+35,00","+33,33%"]}), {}]});
        const footer = {classList:{contains:s=>s==="saldo_btm"},cells:[node("Summe in Wertpapierart (Alle):")],querySelectorAll:s=>[node("240,00 EUR")]};
        const rows=[{querySelector:()=>true},pos("TEST01","140,00","EUR"),pos("TEST02","100,00","CAD"),footer];
        const getComputedStyle = el => ({visibility:el.hidden ? "hidden" : "visible"});
        const table = {rows,getClientRects:()=>[1],hidden:false};
        const document={querySelectorAll:()=>[table]};
        """)
        func snapshot() -> [[String]]? {
            (depot.evaluateScript(DABTable.depotScript)?.toDictionary()?["positions"] as? [[String]])
        }
        let positions = snapshot()!
        XCTAssertTrue(positions.count == 2 && positions[1][9] == "CAD" && positions[1][10] == "100,00")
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

    func testPDFRoutes() throws {
        let postURL = "https://b2b.dab-bank.de/Tradingcenter/Postmanager/index.xhtml"
        let demoURL = postURL + "/Beispiel%20A.pdf?showDocument&conversationContext=demo"
        XCTAssertTrue(DABTable.postPage(URL(string: postURL)))
        XCTAssertTrue(DABTable.isDocumentResponse(URL(string: demoURL), status: 200, mime: "application/pdf"))
        XCTAssertTrue(!DABTable.isDocumentResponse(URL(string: demoURL), status: 403, mime: "application/pdf"))
        XCTAssertTrue(!DABTable.isDocumentResponse(URL(string: demoURL), status: 200, mime: "text/html"))
        for candidate in [
            demoURL.replacingOccurrences(of: "https:", with: "http:"),
            demoURL.replacingOccurrences(of: "bank.de", with: "bank.de.invalid"),
            demoURL.replacingOccurrences(of: "bank.de", with: "bank.de:444"),
            demoURL.replacingOccurrences(of: "Postmanager", with: "Konto"),
            postURL + "/Test.pdf", postURL + "/Test.html?showDocument",
            postURL + "/folder%2FTest.pdf?showDocument", postURL + "/Test.pdf?other=showDocument"
        ] {
            XCTAssertTrue(!DABTable.postPDF(URL(string: candidate)))
        }
        XCTAssertTrue(DABPost.fields(["  Beispiel   Test ","0000 0000 1234","01.03.2026"]) == ["Beispiel Test","000000001234","01.03.2026"])
        XCTAssertTrue(DABPost.fields(["Test","123xxx","01.03.2026"]) == nil)
        XCTAssertTrue(DABPost.fields(["Test","1234567890",""]) == nil)
        let testPDF = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".pdf")
        defer { try? FileManager.default.removeItem(at: testPDF) }
        var box = CGRect(x: 0,y: 0,width: 240,height: 100)
        let writer = CGContext(testPDF as CFURL, mediaBox: &box, nil)!
        writer.beginPDFPage(nil)
        writer.fill(CGRect(x:10,y:12,width:40,height:30))
        writer.endPDFPage()
        writer.closePDF()
        let original = try Data(contentsOf: testPDF)
        XCTAssertTrue(DABOriginal.read(testPDF) == original)
        try Data("<html>login</html>".utf8).write(to: testPDF)
        XCTAssertTrue(DABOriginal.read(testPDF) == nil)
    }

    func testAccountSwitch() throws {

        let batchContext = JSContext()!
        batchContext.evaluateScript("""
        const location = {origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/"};
        let product="cash", mode="login", wanted="", auth=false, clicks=0;
        const getComputedStyle=el=>({visibility:el.hidden?"hidden":"visible"});
        const selected = {id:"accountNo:selectedItem",textContent:"000000001111",getClientRects:()=>[1]};
        const link = {origin:location.origin,pathname:"/Tradingcenter/Konto/Kontouebersicht/index.xhtml",search:"",hash:"",hasAttribute:()=>false,click(){clicks++;location.pathname=this.pathname}};
        const numbers=["000000001111","000000002222"];
        const list={querySelectorAll:()=>numbers.map(number=>({querySelector:()=>({
         querySelector:()=>({textContent:number}),getAttribute:key=>key==="href"?"#":"jsf.ajax.request",
         click(){clicks++;selected.textContent=number}
        })}))};
        let fields=[],qrImages=[];
        const old={isConnected:true};
        const table={getClientRects:()=>[1],rows:[{cells:[{innerText:"Saldo per 01.01.2026"}]}, {},old,{}]};
        const document={readyState:"complete",querySelector:s=>s.startsWith("img#")?qrImages[0]:s.includes("securityLogoff")&&auth,
         querySelectorAll:s=>s.startsWith("input:")?fields:s==="a[href]"?[link]:s.startsWith("img#")?qrImages:s.includes("selectedItem")?[selected]:[table],
         getElementById:s=>s===selected.id.replace("selectedItem","list")?list:null};
        """)
        func stage(_ change: String, _ expectedState: String) {
            batchContext.evaluateScript(change)
            let result = batchContext.evaluateScript(DABTable.batchScript)!.toDictionary()!
            XCTAssertTrue(result["state"] as? String == expectedState, "Expected " + expectedState)
        }
        stage("", "wait")
        stage("auth=true;document.body={innerText:'SecurePlus QR-Code'}", "wait")
        stage("mode='open'", "wait")
        stage("mode='login';document.body.innerText='';fields=[{id:'secureTan',getClientRects:()=>[1]}]", "wait")
        stage("fields=[];link.origin='https://invalid.example'", "wait")
        stage("link.origin=location.origin;link.search='?unexpected=1'", "wait")
        stage("mode='open'", "link")
        stage("link.search='';link.hash='#unexpected'", "link")
        stage("mode='login'", "wait")
        stage("link.hash='';qrImages=[{hidden:false,getClientRects:()=>[1]}]", "wait")
        stage("qrImages[0].hidden=true", "signedIn")
        stage("qrImages=[]", "signedIn")
        stage("mode='open';link.origin='https://invalid.example'", "link")
        XCTAssertTrue(batchContext.evaluateScript("clicks")!.toInt32() == 0)
        stage("link.origin=location.origin","moving")
        stage("mode='inspect';location.pathname='/Tradingcenter/Konto/Kontouebersicht/'","ready")
        stage("location.pathname='/Tradingcenter/Konto/Kontouebersicht'","ready")
        stage("location.pathname='/Tradingcenter/Konto/Kontouebersicht/other.xhtml'","wait")
        stage("location.pathname=link.pathname","ready")
        stage("wanted=numbers[1];mode='select'", "moving")
        stage("mode='inspect'", "wait")
        stage("old.isConnected=false", "ready")
        stage("numbers.push(numbers[1])", "ambiguous")
        stage("numbers.pop();product='depot';mode='open';wanted='';link.pathname='/Tradingcenter/Depot/Depotuebersicht/index.xhtml'","moving")
        stage("mode='inspect';selected.id='secAccountNo:selectedItem';location.pathname='/Tradingcenter/Depot/Depotuebersicht/'", "ready")
        stage("table.hidden=true", "empty")
        stage("table.hidden=false", "ready")
        stage("mode='select';wanted=numbers[0]","moving")
        stage("mode='inspect'","ready")
        stage("const emptyFooter={isConnected:true};table.rows.splice(1,table.rows.length-1,emptyFooter);mode='select';wanted=numbers[1]", "moving")
        stage("mode='inspect'", "wait")
        stage("emptyFooter.isConnected=false", "ready")
        stage("mode='reopen'", "moving")
        stage("auth=false", "wait")
        XCTAssertTrue(batchContext.evaluateScript("clicks")!.toInt32() == 6)
    }

    func testPostDownloadLimitAndConfirmedPreferences() {
        XCTAssertFalse(DABOriginal.isOversize(-1)) // unknown length: monitor progress
        XCTAssertFalse(DABOriginal.isOversize(32_000_000))
        XCTAssertTrue(DABOriginal.isOversize(32_000_001))

        let prior = DABAccess(access: "demo", identifier: "demo", requiresConfirmation: true,
                              documents: false, filter: true)
        let updated = prior.confirmed(documents: true, filter: false)
        XCTAssertEqual(updated.access, prior.access)
        XCTAssertEqual(updated.identifier, prior.identifier)
        XCTAssertNil(updated.requiresConfirmation)
        XCTAssertEqual(updated.documents, true)
        XCTAssertEqual(updated.filter, false)
    }

    func testPostArchiveRejectsDuplicateTables() {
        let header = ["", "", "Titel", "Konto/Depot", "Status", "Eingang", "Gelesen", "Funktionen"]
        let row = ["", "", "Dokument", "000000001234", "Ungelesen", "01.03.2026", "", ""]
        func tr(_ cells: [String]) -> String {
            "<tr>" + cells.map { "<td>\($0)</td>" }.joined() + "</tr>"
        }
        let table = "<table id=\"tableInhalt\">" + tr(header) + tr(row) + "</table>"
        XCTAssertNotNil(DABPost.read(Data(table.utf8)))
        XCTAssertNil(DABPost.read(Data((table + "<table ID = 'tableInhalt'></table>").utf8)))
        XCTAssertNil(DABPost.read(Data((table + table).utf8)))
    }

    func testPostSearch() throws {

        let pm = JSContext()!
        pm.evaluateScript("""
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/Depot/Depotuebersicht/"};
        let mode="open",expected=[],opened=[],auth=true;
        const nav={origin:location.origin,pathname:"/Tradingcenter/Postmanager/index.xhtml",hasAttribute:()=>false,click(){location.pathname="/Tradingcenter/Postmanager/"}};
        const cell=textContent=>({textContent});
        const row=(id,status,number)=>({id,cells:["","","Dokument",number,status,"01.03.2026","",""].map((t,i)=>i!==2?cell(t):{
         textContent:t,querySelector:()=>({getAttribute:key=>key==="href"?"#":"setDocumentRead("+id+");submitForm(documentId)",click(){opened.push(id)}})
        })});
        const rows=[{cells:["","","Titel","Konto/Depot","Status","Eingang","Gelesen","Funktionen"].map(cell)},row("101","Ungelesen","000000001234"),row("102","Gelesen","000000001234")];
        let searches=0,display={isConnected:true,innerHTML:"initial",textContent:"keine Dokumente gefunden"};
        const searchButton={getAttribute:key=>"myfaces.oam.submitForm()",click:()=>searches++};
        const searchLabel={textContent:"Dokumente suchen",getClientRects:()=>[1],closest:()=>searchButton};
        let labels=[searchLabel],results=[];
        const document={readyState:"complete",getElementById:()=>display,querySelector:s=>auth&&s.includes("securityLogoff"),querySelectorAll:s=>s==="a[href]"?[nav]:s.includes("dokumente_suchen")?labels:results};
        """)
        func post16(_ command:String) -> [AnyHashable:Any] {
            pm.evaluateScript(command)
            return pm.evaluateScript(DABPost.batch)!.toDictionary()!
        }
        XCTAssertTrue(post16("")["state"] as? String == "moving")
        XCTAssertTrue(post16("mode='prepareSearch';document.readyState='loading'")["state"] as? String == "wait")
        XCTAssertTrue(post16("document.readyState='complete';labels=[]")["state"] as? String == "noSearch")
        XCTAssertTrue(post16("labels=[searchLabel,searchLabel]")["state"] as? String == "noSearch")
        XCTAssertTrue(post16("labels=[searchLabel]")["empty"] as? Bool == true)
        XCTAssertTrue(post16("mode='search'")["state"] as? String == "searching")
        XCTAssertTrue(post16("mode='list'")["state"] as? String == "wait")
        XCTAssertTrue(post16("")["state"] as? String == "wait")
        XCTAssertTrue(pm.evaluateScript("searches")!.toInt32() == 1)
        XCTAssertTrue(post16("display.isConnected=false;display={isConnected:true,innerHTML:'empty',textContent:'keine Dokumente gefunden'}")["state"] as? String == "none")
        XCTAssertTrue(post16("mode='search';display=null")["state"] as? String == "searching")
        XCTAssertTrue(post16("mode='list'")["state"] as? String == "wait")
        XCTAssertTrue(post16("display={isConnected:true,innerHTML:'empty',textContent:'keine Dokumente gefunden'}")["state"] as? String == "none")
        // Full navigation resets the isolated world. A repeated placeholder
        // cannot confirm a completed search; newly appearing empty text can.
        XCTAssertTrue(post16("delete globalThis.dabPendingSearch;expected=['empty']")["state"] as? String == "wait")
        XCTAssertTrue(post16("expected=['notEmpty']")["state"] as? String == "none")
        XCTAssertTrue(post16("mode='search'")["state"] as? String == "searching")
        let candidates = post16("mode='list';display.innerHTML='updated';display.textContent='Titel';results=[{rows}]")["items"] as! [[String]]
        XCTAssertTrue(candidates == [["101","Dokument","000000001234","01.03.2026"]])
        pm.setObject(candidates[0], forKeyedSubscript:"candidate" as NSString)
        XCTAssertTrue(post16("mode='download';expected=candidate;rows[1].cells[3].textContent='000000005678'")["state"] as? String == "notFound")
        XCTAssertTrue(post16("rows[1].cells[3].textContent=candidate[2]")["state"] as? String == "clicked")
        XCTAssertTrue(post16("rows[1].cells[4].textContent='Gelesen'")["state"] as? String == "notFound")
        XCTAssertTrue(post16("auth=false")["state"] as? String == "blocked")
        XCTAssertTrue(pm.evaluateScript("opened.join(',')")!.toString() == "101")
    }

    func testCostFilter() throws {
        for title in ["Kostenausweis - ex ante DE0000000000 vom 01.01.2026", "Kostenausweis – Ex‑ante", "KOSTENAUSWEIS EX ANTE", "Kostenausweis: ex ante"] {
            XCTAssertTrue(DABPost.isExAnteCost(title))
        }
        for title in ["Kostenausweis - ex post", "Kostenausweis", "Jahreskostenbericht", "Abrechnung mit Kostenausweis - ex ante", "Kostenausweis - ex anteilig"] {
            XCTAssertTrue(!DABPost.isExAnteCost(title))
        }
    }

    func testPeriodSubmitRejectsOverridesAndUnrelatedForms() {
        let period = JSContext()!
        period.evaluateScript("""
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/Konto/Kontouebersicht/index.xhtml"};
        location.href=location.origin+location.pathname;
        class URL {
            constructor(s) { this.origin=s.split('/').slice(0,3).join('/');this.pathname=s.slice(this.origin.length);this.username="";this.password=""; }
        }
        let mode="submit",wanted="000000001111",today="29.03.2026",starts=["27.02.2026"],clicks=0;
        const show=el=>Object.assign(el,{getClientRects:()=>[1]});
        const getComputedStyle=el=>({visibility:"visible"});
        const selected=show({id:"accountNo:selectedItem",textContent:wanted});
        const cell=innerText=>({innerText});
        const table=show({rows:[
          show({cells:["Saldo per 01.03.2026","0,00","EUR"].map(cell)}),
          show({cells:["Buchungssaldo per 01.02.2026","0,00","EUR"].map(cell)})
        ]});
        const form={action:location.href,method:"post",target:""};
        const option={textContent:"Letzte 30 Tage",disabled:false,selected:true,index:0};
        const select=show({form,options:[option],disabled:false});
        let override="";
        const button=show({id:"period:submitSearch",tagName:"BUTTON",form,disabled:false,
            closest:()=>form,hasAttribute:k=>k===override,click(){clicks++}});
        const document={querySelector:s=>s.includes("securityLogoff"),
           querySelectorAll:s=>s==="table"?[table]:s.includes("selectedItem")?[selected]:s==="select"?[select]:s.includes("radio")?[]:[button]};
        """)
        func stage(_ change: String, _ expected: String) {
            period.evaluateScript(change)
            XCTAssertEqual(period.evaluateScript(DABTable.periodScript)?.toString(), expected)
        }
        stage("override='formaction'", "search")
        stage("override='formtarget'", "search")
        stage("override='formmethod'", "search")
        stage("override='';button.form={}", "search")
        stage("button.form=form;form.action='https://invalid.example/Tradingcenter/Konto/Kontouebersicht/index.xhtml'", "filter")
        stage("form.action=location.origin+'/Tradingcenter/other/index.xhtml'", "filter")
        stage("form.action=location.href;form.target='_blank'", "filter")
        stage("form.target='';form.method='get'", "filter")
        XCTAssertEqual(period.evaluateScript("clicks")?.toInt32(), 0)
        stage("form.method='post'", "submitted")
        XCTAssertEqual(period.evaluateScript("clicks")?.toInt32(), 1)
    }

    @MainActor
    func testBrowserHostRecreationKeepsVisibleSheetAndRestoresBackground() {
        let session = DABSession()
        let main = NSView(), details = NSView(), replacement = NSView(), approval = NSView()
        session.attachBrowserHost(main)
        session.attachBrowserHost(details, approval: true)
        XCTAssertTrue(session.web.superview === details)
        session.attachBrowserHost(replacement)
        session.detachBrowserHost(main)
        XCTAssertTrue(session.web.superview === details, "Background recreation must not interrupt details")
        session.attachBrowserHost(approval, approval: true, securePlus: true)
        XCTAssertTrue(session.web.superview === approval)
        session.updateCompactLayout(false)
        XCTAssertEqual(session.web.alphaValue, 0)
        session.detachBrowserHost(approval)
        XCTAssertTrue(session.web.superview === details)
        XCTAssertEqual(session.web.alphaValue, 1)
        session.detachBrowserHost(details)
        XCTAssertTrue(session.web.superview === replacement)
        session.detachBrowserHost(replacement)
        XCTAssertNil(session.web.superview)
    }

    @MainActor
    func testSecurePlusWindowHandoff() {
        let main = NSView(frame: NSRect(x: 0, y: 0, width: 900, height: 620))
        let panel = NSView(frame: NSRect(x: 0, y: 0, width: 420, height: 470))
        let content = NSView()
        DABWindowHost.mount(content, in: main)
        DABWindowHost.mount(content, in: panel)
        XCTAssertTrue(main.subviews.isEmpty)
        XCTAssertTrue(content.superview === panel)
        XCTAssertEqual(content.frame, panel.bounds)
        DABWindowHost.mount(content, in: main)
        XCTAssertTrue(panel.subviews.isEmpty)
        XCTAssertTrue(content.superview === main)
        XCTAssertEqual(content.frame, main.bounds)
    }

    @MainActor
    func testCompactApprovalDoesNotHideRestoredFullPage() {
        let session = DABSession()
        let main = NSView(), approval = NSView()
        session.browserHost = main
        session.securePlusHost = approval
        DABWindowHost.mount(session.web, in: approval)
        session.updateCompactLayout(true)
        session.updateCompactLayout(false)
        XCTAssertEqual(session.web.alphaValue, 0)
        DABWindowHost.mount(session.web, in: main)
        session.restoreFullPageVisibility()
        XCTAssertEqual(session.web.alphaValue, 1)
    }

    func testCompactSecurePlus() {
        let layoutContext = JSContext()!
        layoutContext.evaluateScript("""
        const window=globalThis;window.top=window;
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/",href:"https://b2b.dab-bank.de/Tradingcenter/"};
        class URL {constructor(s){this.origin=s.split('/').slice(0,3).join('/');this.pathname=s.slice(this.origin.length)}}
        let mutation, observesAttributes=false,observedBody=false;
        class MutationObserver {constructor(cb){mutation=cb}
          observe(target,opts){if(target===body && opts.characterData)observedBody=true;if(opts.attributes)observesAttributes=true}
          disconnect(){}}
        const getComputedStyle=el=>({visibility:"visible",order:el.mark==="item1"?"2":"0"});
        const element=(parentElement=null)=>({parentElement,isConnected:true,getClientRects:()=>[1],
         listeners:{},addEventListener(k,f){this.listeners[k]=f},removeEventListener(k){delete this.listeners[k]},
         setAttribute(k,v){this.mark=v},removeAttribute(){delete this.mark},hasAttribute(){return false},getAttribute(){return null}});
        let compact=true,warning=false;
        const note={...element(),innerText:"Fehler",contains:()=>false,matches:()=>false,querySelector:()=>null};
        const body=element(),form=element(body),qr=element(form),field=element(form),submit=element(form);
        body.innerText="SecurePlus";
        form.method="post";form.action=location.href;form.contains=el=>el.parentElement===form;
        form.querySelectorAll=()=>[submit];form.elements=[field,submit];
        qr.complete=true;qr.naturalWidth=300;
        field.type="password";field.name="securePlusTan";field.form=form;
        submit.innerText="Weiter";submit.tagName="BUTTON";
        Object.defineProperty(field,"value",{get(){throw Error("unexpected input access")}});
        Object.defineProperty(qr,"src",{get(){throw Error("unexpected QR access")}});
        let images=[qr],inputs=[field];
        const document={readyState:"complete",body,head:{append(){}},createElement:()=>({remove(){}}),
         querySelector:s=>warning,querySelectorAll:s=>s==="input"?inputs:s==="img#strongLogin_confirm_def_auth_securePlusCodeImage"?images:warning?[note]:[]};
        """)
        func checkLayout(_ change:String,_ expected:Bool) {
            layoutContext.evaluateScript(change)
            let result=layoutContext.evaluateScript(DABLogin.compactScript)
            XCTAssertTrue(layoutContext.exception == nil && (result?.isBoolean == true && result?.toBool() == true) == expected,change)
        }
        checkLayout("images=[]",false)
        checkLayout("images=[qr,qr]",false)
        checkLayout("images=[qr];inputs=[field,field]",false)
        checkLayout("inputs=[field];form.action='https://invalid.example/Tradingcenter/'",false)
        checkLayout("form.action=location.href;submit.innerText='Überweisen'",false)
        checkLayout("submit.innerText='Weiter';inputs=[field,{...element(),type:'text',name:'search'}]",true)
        checkLayout("body.innerText=''",true)
        checkLayout("warning=true",false)
        func checkNotice(_ change:String,_ code:String) {
            layoutContext.evaluateScript(change)
            let result=layoutContext.evaluateScript(DABLogin.compactScript)
            XCTAssertTrue(layoutContext.exception == nil && result?.toString()==code,change)
        }
        checkNotice("","Q01c")
        checkNotice("note.innerText='Die TAN ist ungültig.'","Q01a")
        checkNotice("note.innerText='Bitte die TAN eingeben';note.matches=()=>true","Q01b")
        checkLayout("note.matches=()=>false;body.innerText='Falls der QR-Code abgelaufen ist, aktualisieren Sie die Seite.'",true)
        XCTAssertTrue(layoutContext.evaluateScript("note.mark==='item3'")!.toBool())
        // The same external notice node can change text without changing identity.
        checkLayout("note.innerText='SecurePlus Fehler'",false)
        checkNotice("","Q01c")
        checkLayout("note.innerText='Bitte die TAN eingeben'",true)
        XCTAssertTrue(layoutContext.evaluateScript("observedBody")!.toBool())
        layoutContext.evaluateScript("note.innerText='SecurePlus Fehler';mutation([{type:'characterData',target:note}])")
        XCTAssertTrue(layoutContext.evaluateScript("!note.mark && !body.mark")!.toBool())
        checkNotice("","Q01c")
        checkLayout("note.innerText='Bitte die TAN eingeben'",true)
        layoutContext.evaluateScript("let noticePrevented=false;note.innerText='SecurePlus Fehler';form.listeners.submit({preventDefault(){noticePrevented=true},stopImmediatePropagation(){}})")
        XCTAssertTrue(layoutContext.evaluateScript("noticePrevented && !note.mark && !body.mark")!.toBool())
        checkLayout("delete globalThis.gcSecureLayoutInvalidated;note.innerText='Bitte die TAN eingeben'",true)
        checkLayout("note.innerText='Die Anmeldung ist fehlgeschlagen.'",false)
        checkNotice("warning=false;body.innerText='Ihre Sitzung ist abgelaufen.'","Q01a")
        checkNotice("body.innerText='Auftrag freigeben'","Q01a")
        checkLayout("body.innerText='SecurePlus';warning=false",true)
        checkLayout("body.textContent='Zahlung freigeben'",false)
        checkNotice("","Q01a")
        checkLayout("body.textContent='SecurePlus';submit.innerText='Freigeben'",false)
        checkNotice("","Q04")
        checkLayout("submit.innerText='Weiter';form.elements=[field,submit,{type:'hidden',name:'amount'}]",false)
        checkNotice("","Q03")
        checkLayout("form.elements=[field,submit,{type:'hidden',name:'javax.faces.ViewState'}]",true)
        // Synchronous hidden-field changes must not wait for observer delivery.
        layoutContext.evaluateScript("let hiddenPrevented=false;form.elements.push({type:'hidden',name:'payee'});form.listeners.submit({preventDefault(){hiddenPrevented=true},stopImmediatePropagation(){}})")
        XCTAssertTrue(layoutContext.evaluateScript("hiddenPrevented && !field.mark && !body.mark")!.toBool())
        checkLayout("delete globalThis.gcSecureLayoutInvalidated;form.elements=[field,submit]",true)
        checkLayout("body.textContent='Ungewöhnliche Anmeldung erkannt'",false)
        checkNotice("","Q01a")
        checkLayout("body.textContent='SecurePlus';body.innerText='SecurePlus'",true)
        checkLayout("compact=false",false)
        XCTAssertTrue(layoutContext.evaluateScript("!field.mark && !qr.mark && !body.mark")!.toBool())
        checkLayout("compact=true",true)
        XCTAssertTrue(layoutContext.evaluateScript("observesAttributes")!.toBool())
        // A post-validation mutation removes compact styling and latches full-page mode.
        checkLayout("form.action=location.href+'changed';mutation([{type:'attributes',target:form}])",false)
        XCTAssertTrue(layoutContext.evaluateScript("!field.mark && !qr.mark && !body.mark")!.toBool())
        checkLayout("form.action=location.href",false)
        // Model a new document and a mutation before observer delivery.
        checkLayout("delete globalThis.gcSecureLayoutInvalidated",true)
        layoutContext.evaluateScript("let prevented=false;form.method='get';form.listeners.submit({preventDefault(){prevented=true},stopImmediatePropagation(){}})")
        XCTAssertTrue(layoutContext.evaluateScript("prevented && !field.mark && !body.mark")!.toBool())
        checkLayout("form.method='post'",false)
        checkLayout("delete globalThis.gcSecureLayoutInvalidated;location.origin='https://invalid.example'",false)
    }

    func testLoginGuard() throws {
        let js19 = JSContext()!
        js19.evaluateScript("""
        const window=globalThis; window.top=window;
        const location={origin:"https://b2b.dab-bank.de",pathname:"/Tradingcenter/",href:"https://b2b.dab-bank.de/Tradingcenter/"};
        class URL { constructor(s){this.origin=s.split('/').slice(0,3).join('/');this.pathname=s.slice(this.origin.length)} }
        const Event=function(){};
        let submit=false,access="test-number",identifier="test-id",sent=0,challenge=false,auth=false;
        const qr={hidden:false,getClientRects:()=>[1]};
        const getComputedStyle=el=>({visibility:el.hidden?"hidden":"visible"});
        const form={isConnected:true,method:"post",action:location.href,innerText:"Kunden-Login Zugangsnummer Identifier"};
        const input=(type,id)=>({type,id,name:id,form,value:"",labels:[],getAttribute:()=>null,getClientRects:()=>[1],dispatchEvent:()=>{}});
        const fields=[input("text","access"),input("password","identifier")];
        const button={tagName:"A",innerText:"Login",getClientRects:()=>[1],getAttribute:k=>k==="href"?"#":null,hasAttribute:()=>false,click:()=>sent++};
        let controls=[button]; form.querySelectorAll=s=>s==="input"?fields:controls;
        const document={readyState:"complete",body:{innerText:""},forms:[form],querySelector:s=>s.includes("securityLogoff")?auth:challenge,
          querySelectorAll:s=>s.startsWith("img#")&&challenge?[qr]:[]};
        """)
        func stage19(_ change:String,_ result:String) {
            js19.evaluateScript(change)
            XCTAssertTrue(js19.evaluateScript(DABLogin.script)!.toString()==result,result)
        }
        stage19("","manual")
        stage19("fields[0].labels=[{textContent:'Zugangsnummer'}];fields[1].labels=[{textContent:'Identifier'}]","ready")
        stage19("fields.reverse()","manual")
        stage19("fields.reverse()","ready")
        stage19("location.origin='https://invalid.example';submit=true","blocked")
        stage19("location.origin='https://b2b.dab-bank.de';form.action='https://invalid.example/Tradingcenter/'","form")
        stage19("form.action=location.href;challenge=true","challenge")
        stage19("challenge=false;fields.push(input('text','tan'))","manual")
        stage19("fields.pop();form.method='get'","form")
        stage19("form.method='post';fields[0].value='already-entered'","manual")
        stage19("fields[0].value=''","sent")
        stage19("","pending")
        stage19("auth=true;challenge=true;qr.hidden=false","challenge")
        stage19("qr.hidden=true","signedIn")
        stage19("challenge=false","signedIn")
        XCTAssertTrue(js19.evaluateScript("sent")!.toInt32()==1)
        let resetLogin = "auth=false;globalThis.dabLoginSent=false;fields.forEach(f=>f.value='');"
        stage19(resetLogin+"button.innerText='Login »';button.disabled=true;fields[1].dispatchEvent=()=>button.disabled=false","sent")
        stage19(resetLogin+"controls=[{...button,tagName:'INPUT',type:'button',innerText:'',getAttribute:k=>k==='value'?'Log-in':null}]","sent")
        stage19(resetLogin+"let inputEvents=0;fields[0].dispatchEvent=()=>inputEvents++;controls=[button,button]","click")
        XCTAssertTrue(js19.evaluateScript("inputEvents===0")!.toBool())
        XCTAssertTrue(js19.evaluateScript("fields.every(f=>f.value==='') && !globalThis.dabLoginSent")!.toBool())
        stage19("submit=false","ready")
        stage19("submit=true;controls=[button]","sent")
        stage19("","pending")
        stage19(resetLogin+"inputEvents=0;controls=[]","click")
        XCTAssertTrue(js19.evaluateScript("inputEvents===0")!.toBool())
        stage19(resetLogin+"controls=[{...button,getAttribute:()=> 'https://invalid.example'}]","click")
        XCTAssertTrue(js19.evaluateScript("inputEvents===0")!.toBool())
        stage19(resetLogin+"controls=[{...button,innerText:'Login vergessen'}]","click")
        stage19(resetLogin+"controls=[button];fields[0].dispatchEvent=()=>{fields[0].value='changed'}","click")
        XCTAssertTrue(js19.evaluateScript("sent")!.toInt32()==4)

    }

    func testLocalKeychain() throws {
        var fakeStore = [String:Data]()
        func fakeKey(_ q:[String:Any]) -> String {
            XCTAssertTrue(q[kSecAttrSynchronizable as String] as? Bool == false)
            let account = q[kSecAttrAccount as String] as! String
            return account + ":" + String(q[kSecUseDataProtectionKeychain as String] as? Bool == true)
        }
        let fake = AdvanziaKeychainClient(copy:{ q in
            if let data=fakeStore[fakeKey(q)] { return (errSecSuccess,data) }
            return (errSecItemNotFound,nil)
        },add:{ q in
            XCTAssertTrue((q[kSecAttrAccessible as String] as? String) == (kSecAttrAccessibleWhenUnlockedThisDeviceOnly as String))
            if fakeStore[fakeKey(q)] != nil { return errSecDuplicateItem }
            fakeStore[fakeKey(q)] = q[kSecValueData as String] as? Data
            return errSecSuccess
        },update:{ q, attributes in
            guard fakeStore[fakeKey(q)] != nil else { return errSecItemNotFound }
            fakeStore[fakeKey(q)] = attributes[kSecValueData as String] as? Data
            return errSecSuccess
        },delete:{q in
            fakeStore.removeValue(forKey:fakeKey(q))
            return errSecSuccess
        })
        let testID = UUID()
        var noProtectedKeychain = fake
        noProtectedKeychain.add = { query in
            XCTAssertEqual(query[kSecUseDataProtectionKeychain as String] as? Bool, true,
                           "A missing entitlement must not trigger a legacy write")
            return errSecMissingEntitlement
        }
        XCTAssertThrowsError(try DABSecrets.save(DABAccess(access: "demo", identifier: "synthetic", documents: false, filter: true), testID, using: noProtectedKeychain))
        XCTAssertTrue(fakeStore.isEmpty)
        XCTAssertThrowsError(try DABSecrets.save(DABAccess(access: "demo", identifier: "synthetic", documents: false, filter: true), testID, using: fake, whileMapped: { false }))
        XCTAssertTrue(fakeStore.isEmpty)
        try DABSecrets.save(DABAccess(access:"demo",identifier:"synthetic",documents:false,filter:true),testID,using:fake)
        let local = try DABSecrets.read(testID,using:fake)
        let other = try DABSecrets.read(UUID(),using:fake)
        XCTAssertTrue(local?.access=="demo" && local?.identifier=="synthetic" && other==nil)
        let first = try XCTUnwrap(local)
        // Simulate a leftover unprotected copy from an earlier build.
        fakeStore[testID.uuidString + ":false"] = try JSONEncoder().encode(first)
        try DABSecrets.save(first, testID, using: fake)
        XCTAssertNil(fakeStore[testID.uuidString + ":false"])
        XCTAssertEqual(fakeStore.count, 1)
        XCTAssertThrowsError(try DABSecrets.reserveAttempt(first, testID, using: fake, whileMapped: { false }))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake), first)
        var broken = fake
        broken.update = { _, _ in errSecAuthFailed }
        XCTAssertThrowsError(try DABSecrets.reserveAttempt(first, testID, using: broken))
        try DABSecrets.reserveAttempt(first, testID, using: fake)
        let blocked = try XCTUnwrap(DABSecrets.read(testID, using: fake))
        XCTAssertEqual(blocked.requiresConfirmation, true)
        XCTAssertThrowsError(try DABSecrets.reserveAttempt(first, testID, using: fake))
        XCTAssertThrowsError(try DABSecrets.reserveAttempt(blocked, testID, using: fake))
        XCTAssertTrue(try DABSecrets.savePreferences(testID, documents: true, filter: false, using: fake))
        let updated = try XCTUnwrap(DABSecrets.read(testID, using: fake))
        XCTAssertEqual(updated.access, first.access)
        XCTAssertEqual(updated.identifier, first.identifier)
        XCTAssertEqual(updated.requiresConfirmation, true)
        XCTAssertEqual(updated.documents, true)
        XCTAssertEqual(updated.filter, false)
        XCTAssertThrowsError(try DABSecrets.savePreferences(testID, documents: false, filter: true,
                                                             using: fake, whileMapped: { false }))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake), updated)
        XCTAssertTrue(try DABSecrets.savePreferences(testID, documents: nil, filter: true, using: fake))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake)?.documents, true)
        try DABSecrets.save(first, testID, using: fake)
        XCTAssertEqual(try DABSecrets.read(testID, using: fake), first)
        XCTAssertTrue(try DABSecrets.savePreferences(testID, documents: true, filter: false, using: fake))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake)?.requiresConfirmation, first.requiresConfirmation)
        XCTAssertTrue(try DABSecrets.savePreferences(testID, documents: false, filter: true, using: fake))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake), first)
        // Unchanged preferences must still upgrade a legacy fallback item.
        let legacy = fakeStore.removeValue(forKey: testID.uuidString + ":true")
        fakeStore[testID.uuidString + ":false"] = legacy
        XCTAssertTrue(try DABSecrets.savePreferences(testID, documents: nil, filter: true, using: fake))
        XCTAssertNil(fakeStore[testID.uuidString + ":false"])
        XCTAssertNotNil(fakeStore[testID.uuidString + ":true"])
        XCTAssertThrowsError(try DABSecrets.delete(testID, using: fake, whileRetired: { false }))
        XCTAssertEqual(try DABSecrets.read(testID, using: fake), first, "a restored live profile stays")
        try DABSecrets.delete(testID,using:fake)
        XCTAssertFalse(try DABSecrets.savePreferences(testID, documents: true, filter: false, using: fake))
        XCTAssertThrowsError(try DABSecrets.save(first, testID, using: fake, whileMapped: { false }))
        XCTAssertTrue(fakeStore.isEmpty)
        // A build without the protected-store entitlement cannot prove that
        // a credential written by another build has gone. Still clean legacy.
        try DABSecrets.save(first, testID, using: fake)
        fakeStore[testID.uuidString + ":false"] = try JSONEncoder().encode(first)
        var denied = fake
        var deletionAttempts: [Bool] = []
        denied.delete = { query in
            let protected = query[kSecUseDataProtectionKeychain as String] as? Bool == true
            deletionAttempts.append(protected)
            if protected { return errSecMissingEntitlement }
            return fake.delete(query)
        }
        XCTAssertThrowsError(try DABSecrets.delete(testID, using: denied)) {
            guard case .cleanupRequired? = $0 as? DABSecrets.Failure else { return XCTFail("Expected pending cleanup") }
        }
        XCTAssertEqual(deletionAttempts, [true, false])
        XCTAssertNotNil(fakeStore[testID.uuidString + ":true"])
        XCTAssertNil(fakeStore[testID.uuidString + ":false"])
        try DABSecrets.delete(testID, using: fake)
        XCTAssertTrue(fakeStore.isEmpty)
        // Both add and update must report cleanup failure rather than pretend
        // the alternate protection class was removed successfully.
        var cannotClean = fake
        cannotClean.delete = { _ in errSecAuthFailed }
        for addFirst in [false, true] {
            if !addFirst { try DABSecrets.save(first, testID, using: fake) }
            fakeStore[testID.uuidString + ":false"] = try JSONEncoder().encode(first)
            XCTAssertThrowsError(try DABSecrets.save(first, testID, using: cannotClean)) {
                guard case .cleanupRequired? = $0 as? DABSecrets.Failure else { return XCTFail("Expected retirement") }
            }
            try DABSecrets.delete(testID, using: fake)
        }
    }

}
#endif
