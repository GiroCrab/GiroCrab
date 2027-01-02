import XCTest
import SwiftUI
import GiroCrabCore
@testable import GiroCrabUI

/// „Lastschrifteinzug“ (#143): the page loads mandates through the core, saves
/// them and prepares a collection.
@MainActor
final class DirectDebitTests: XCTestCase {
    private var model: AppModel!

    override func setUp() async throws {
        model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        XCTAssertEqual(model.vaultState, .open)
    }

    override func tearDown() async throws { model = nil }

    /// Waits for the background tasks the model starts (saves are async).
    private func settle() async {
        for _ in 0..<50 {
            try? await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    func testDemoVaultHasMandatesAndACreditorID() async throws {
        await model.reloadMandates()
        XCTAssertEqual(model.mandates.count, 4)
        XCTAssertEqual(model.creditorID, "DE98ZZZ09999999999")
        XCTAssertEqual(model.mandates.filter(\.active).count, 3)
    }

    #if os(macOS)
    /// What assistive programs set in the running app; without it SwiftUI builds no tree. Not stored anywhere.
    private func assistive(_ on: NSNumber) {
        NSApplication.shared.perform(NSSelectorFromString("accessibilitySetValue:forAttribute:"), with: on, with: "AXEnhancedUserInterface")
    }

    /// What the page tells assistive programs, once `text` is in it: `DrawnContent` shows no content of a scroll view.
    private func said(until text: String) -> String {
        assistive(true)
        defer { assistive(false) }
        let host = NSHostingView(rootView: DirectDebitsView().environment(model))
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 900, height: 700), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { window.close() }
        func texts(_ element: NSObject) -> [String] {
            ["accessibilityLabel", "accessibilityValue"].compactMap { element.value(forKey: $0) as? String }
                + (element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []).flatMap(texts)
        }
        var all = ""
        for _ in 0..<60 where !all.contains(text) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            all = texts(host).joined(separator: "\n")
        }
        return all
    }

    /// Heading and navigation share one name; without mandates the page says whose money it is about (#1542).
    func testEmptyPageExplainsItself() async throws {
        model.sidebarSelection = .directDebits
        await model.reloadMandates()
        let why = "Lastschriften, die von deinem Konto abgehen"
        let filled = said(until: "Jan Muster")
        XCTAssertTrue(filled.contains("Jan Muster"), filled)
        XCTAssertTrue(filled.contains(model.title), filled)
        XCTAssertFalse(filled.contains(why))
        for mandate in model.mandates { model.deleteMandate(mandate) }
        for _ in 0..<100 where !model.mandates.isEmpty {
            try await Task.sleep(for: .milliseconds(20))
            await model.reloadMandates()
        }
        let empty = said(until: "Lege ein Mandat an")
        XCTAssertTrue(empty.contains(model.title), empty)
        for text in ["Keine Mandate", "Hier ziehst du selbst Geld per Lastschrift ein", why, "Lege ein Mandat an"] {
            XCTAssertTrue(empty.contains(text), "\(text) fehlt in \(empty)")
        }
    }
    #endif

    /// Typing the page's former name still finds it.
    func testPaletteFindsThePageByItsFormerName() {
        let item = CommandPaletteView.directDebitsItem(model)
        XCTAssertTrue(item.matches("lastschriften"))
        XCTAssertTrue(item.matches("lastschrifteinzug"))
        XCTAssertFalse(item.matches("geplant"))
        item.action()
        XCTAssertEqual(model.sidebarSelection, .directDebits)
    }

    #if os(macOS)
    /// Without mandates nothing of the page is out of reach: it scrolls where it is too tall, and only there.
    func testEmptyPageScrollsWhereItDoesNotFit() async throws {
        await model.reloadMandates()
        for mandate in model.mandates { model.deleteMandate(mandate) }
        for _ in 0..<100 where !model.mandates.isEmpty {
            try await Task.sleep(for: .milliseconds(20))
            await model.reloadMandates()
        }
        /// How far the page scrolls; nil: not at all, whatever its height.
        func scrollWay(_ size: CGSize) throws -> CGFloat? {
            let host = NSHostingView(rootView: DirectDebitsView().environment(model))
            let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.3))
            func scroll(in view: NSView) -> NSScrollView? {
                (view as? NSScrollView) ?? view.subviews.lazy.compactMap(scroll).first
            }
            guard let view = scroll(in: host) else { return nil }
            return try XCTUnwrap(view.documentView).frame.height - view.contentView.bounds.height
        }
        XCTAssertGreaterThan(try XCTUnwrap(scrollWay(CGSize(width: 390, height: 380)), "does not scroll"), 50)
        XCTAssertEqual(try XCTUnwrap(scrollWay(CGSize(width: 900, height: 700))), 0, accuracy: 1)
    }
    #endif

    /// The demo vault holds one open return, found at Jan Muster's mandate.
    func testDemoReturnIsFoundAtItsMandate() async throws {
        await model.reloadMandates()
        let jan = try XCTUnwrap(model.mandates.first { $0.reference == "M-2025-014" })
        XCTAssertEqual(model.openMandateReturns.map(\.mandateId), [jan.id])
        XCTAssertEqual(model.openMandateReturns.first?.reasonCode, "AC04")
        XCTAssertEqual(model.openMandateReturns.first?.amountCents, -1_250)
    }

    #if os(macOS)
    func testInactiveMandateSelectionKeepsTheReturnWarningLegible() async throws {
        for look in AppColorLook.allCases {
            for scheme in [ColorScheme.light, .dark] {
                for contrast in [ColorSchemeContrast.standard, .increased] {
                    let palette = ListSelectionPalette.resolve(look, scheme: scheme, contrast: contrast)
                    let row = PaymentRowStyle(selected: true, palette: palette, active: false, hasOpenReturn: true)
                    XCTAssertEqual(row.rowOpacity, 1)
                    XCTAssertTrue(row.showsInactiveReturn)
                    let warning = try XCTUnwrap(row.returnWarning.hexRGB)
                    let background = try XCTUnwrap(palette.fill.hexRGB)
                    XCTAssertGreaterThanOrEqual(ReadableColor.contrast(warning, background),
                                                contrast == .increased ? 7 : 4.5, "\(look) \(scheme) \(contrast)")
                    let unselected = PaymentRowStyle(selected: false, palette: palette, active: false, hasOpenReturn: true)
                    XCTAssertEqual(unselected.rowOpacity, 1)
                    XCTAssertEqual(unselected.returnWarning, Theme.negative)
                    XCTAssertTrue(unselected.showsInactiveReturn)
                    let inactive = PaymentRowStyle(selected: false, palette: palette, active: false)
                    XCTAssertEqual(inactive.rowOpacity, 0.65)
                    XCTAssertFalse(inactive.showsInactiveReturn)
                }
            }
        }
    }
    #endif

    /// A vault of its own with made-up data, for the switch from the demo.
    private func secondVault() throws -> Vault {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("GiroCrab-Mandate-\(UUID().uuidString)")
        addTeardownBlock { for s in ["", "-wal", "-shm", ".lock"] { try? FileManager.default.removeItem(atPath: url.path + s) } }
        return try AppModel.openSeededDemoVault(at: url, key: Data(repeating: 9, count: 32))
    }

    /// Mandate and account ids repeat across vaults: files of the demo must not mark mandates of the own vault.
    func testAnotherVaultDropsTheFormAndItsFiles() async throws {
        let own = try secondVault()
        await model.reloadMandates()
        let shown = try XCTUnwrap(model.effectiveMandateAccount?.id)
        // in the own vault the same ids are mandates of an account that the page does not show
        let accounts = try own.listAccounts().filter { $0.iban.isEmpty && $0.id != shown }.map(\.id)
        for (id, iban) in zip(accounts, ["DE93999999990000000001", "DE66999999990000000002"]) {
            try own.setAccountKind(accountId: id, kind: .checking)
            try own.setAccountIban(accountId: id, iban: iban)
        }
        for m in try own.listMandates(accountId: shown) {
            var draft = MandateDraft(m)
            draft.accountID = accounts[1]
            _ = try own.saveMandate(id: m.id, input: draft.input)
        }
        let before = try own.listMandates(accountId: accounts[1])

        model.openCollection()
        for i in model.collectionLines.indices { model.collectionLines[i].lastCollection = true }
        model.buildCollection(dueDate: Date())
        await settle()
        XCTAssertTrue(model.collectionFiles.contains { $0.sequence == "FNAL" })
        model.editMandate(try XCTUnwrap(model.mandates.first))

        model.useVault(own, demo: false)  // as `showOwnVault()` does
        model.stopAutoSync()
        model.mandateAccountID = accounts[0]
        await model.reloadMandates()
        XCTAssertFalse(model.showCollectionSheet)
        XCTAssertTrue(model.collectionFiles.isEmpty)
        XCTAssertNil(model.mandateDraft)
        // what the buttons of the two forms do with what is left
        if !model.collectionFiles.isEmpty { model.markCollected(model.collectionFiles, dueDate: Date()) }
        model.saveMandateDraft()
        await settle()
        XCTAssertEqual(try own.listMandates(accountId: accounts[1]), before)
    }

    /// The files of the own vault may be at the bank already: the demo does not take their place unasked.
    func testTheDemoWaitsForAnOpenForm() async throws {
        model.demoActive = false
        await model.reloadMandates()
        let own = model.vault
        for open in [{ self.model.openCollection() }, { self.model.editMandate(self.model.mandates[0]) }] {
            open()
            model.toast = nil
            model.showSettings = true
            model.loadDemoData()  // iPhone: „Demo-Daten laden“ in the settings
            XCTAssertFalse(model.showSettings)
            model.showDemo()
            XCTAssertTrue(model.vault === own)
            XCTAssertNotNil(model.toast)
            model.showCollectionSheet = false
            model.mandateDraft = nil
        }
        model.showDemo()
        XCTAssertFalse(model.vault === own, "control")
    }

    func testSavingADraftAddsAMandateAndRejectsBadInput() async throws {
        await model.reloadMandates()
        model.newMandate()
        var draft = try XCTUnwrap(model.mandateDraft)
        draft.name = "Neu Mitglied"
        draft.iban = "DE00"
        draft.reference = "M-NEU"
        model.mandateDraft = draft
        model.saveMandateDraft()
        await settle()
        XCTAssertNotNil(model.mandateError)   // IBAN invalid
        XCTAssertNotNil(model.mandateDraft)   // sheet stays open

        draft.iban = "DE89 3704 0044 0532 0130 00"
        model.mandateDraft = draft
        model.saveMandateDraft()
        await settle()
        XCTAssertNil(model.mandateError)
        XCTAssertNil(model.mandateDraft)
        await model.reloadMandates()
        XCTAssertEqual(model.mandates.count, 5)
        XCTAssertEqual(model.mandates.first { $0.reference == "M-NEU" }?.nextSequence, "FRST")
    }

    func testCollectionBuildsFilesAndMarkingMovesToFollowUps() async throws {
        await model.reloadMandates()
        model.openCollection()
        XCTAssertEqual(model.collectionLines.count, 3)  // active ones only
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        XCTAssertNil(model.mandateError, model.mandateError ?? "")
        // CORE/RCUR (Mia), CORE/FRST (Jan), B2B/RCUR (Muster Bau)
        XCTAssertEqual(model.collectionFiles.count, 3)
        XCTAssertTrue(model.collectionFiles.allSatisfy { $0.xml.contains("<PmtMtd>DD</PmtMtd>") })
        let jan = try XCTUnwrap(model.mandates.first { $0.reference == "M-2025-014" })
        XCTAssertEqual(jan.nextSequence, "FRST")
        model.markCollected(model.collectionFiles, dueDate: Date())
        await settle()
        await model.reloadMandates()
        XCTAssertEqual(model.mandates.first { $0.reference == "M-2025-014" }?.nextSequence, "RCUR")
    }

    /// Files must show what is submitted or marked: an entry changed while they were being built drops them.
    func testFilesBuiltFromEntriesChangedMeanwhileAreDropped() async throws {
        let due = Calendar.current.date(byAdding: .day, value: 5, to: Date())!
        let changes: [(String, (inout CollectionLine) -> Void)] = [
            ("amount", { $0.amountText = "100,00" }), ("tick", { $0.included = false }),
            ("purpose", { $0.purpose = "Anderer Zweck" }), ("last", { $0.lastCollection = true }),
        ]
        await model.reloadMandates()
        for (name, change) in changes {
            model.openCollection()
            model.buildCollection(dueDate: due)
            change(&model.collectionLines[0])
            await settle()
            XCTAssertTrue(model.collectionFiles.isEmpty, name)

            model.buildCollection(dueDate: due)
            await settle()
            XCTAssertFalse(model.collectionFiles.isEmpty, "\(name): built again")
        }
    }

    /// The status of a mandate changed while the form was closed and its files were still being built.
    func testFilesBuiltWhileTheClosedFormLostATickAreDropped() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        model.showCollectionSheet = false
        var changed = model.mandates
        let i = try XCTUnwrap(changed.firstIndex { $0.id == model.collectionLines[0].id })
        changed[i].unclearDues = [day(3)]
        model.refreshCollectionLines(from: changed, of: changed[0].accountId)
        XCTAssertFalse(model.collectionLines[0].included)
        await settle()
        XCTAssertTrue(model.collectionFiles.isEmpty)
    }

    /// Set again by hand before the files are done: they still have the sequence type from before the change.
    func testFilesBuiltBeforeAStatusChangeAreDroppedAlsoWhenTheTickIsSetAgain() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        model.showCollectionSheet = false
        var changed = model.mandates
        let i = try XCTUnwrap(changed.firstIndex { $0.id == model.collectionLines[0].id })
        changed[i].unclearDues = [day(3)]
        model.refreshCollectionLines(from: changed, of: changed[0].accountId)
        XCTAssertFalse(model.collectionLines[0].included)
        model.collectionLines[0].included = true
        await settle()
        XCTAssertTrue(model.collectionFiles.isEmpty)
    }

    /// Another device changed a mandate while the form is open: its files still have the old data. Also when they are
    /// still being built, and when the form was closed meanwhile.
    func testFilesWithOldMandateDataAreDropped() async throws {
        let due = Calendar.current.date(byAdding: .day, value: 5, to: Date())!
        let changes: [(String, Bool, (inout Mandate) -> Void)] = [
            ("IBAN", false, { $0.debtorIban = "DE89370400440532013000" }), ("BIC", false, { $0.debtorBic = "BYLADEM1001" }),
            ("name", false, { $0.debtorName = "Anders" }), ("reference", false, { $0.reference = "M-NEU" }),
            ("date", false, { $0.signedDate = "2020-01-02" }), ("scheme", false, { $0.scheme = $0.scheme == .core ? .b2b : .core }),
            ("sequence", false, { $0.nextSequence = "OOFF" }), ("inactive", false, { $0.active = false }),
            ("one-off", false, { $0.oneOff.toggle() }), ("default purpose", true, { $0.defaultPurpose = "Anders" }),
            ("note", true, { $0.note = "Anders" }), ("default amount", true, { $0.defaultAmountCents = 1 }),
        ]
        await model.reloadMandates()
        for (name, same, change) in changes {
            let built = try XCTUnwrap(model.mandates.first)
            var now = built
            change(&now)
            XCTAssertNotEqual(now, built, "control: \(name)")
            XCTAssertEqual(now.givesSameDebit(as: built, purpose: "Beitrag"), same, name)
        }
        var empty = try XCTUnwrap(model.mandates.first), other = empty
        other.defaultPurpose = "Anders"
        XCTAssertFalse(other.givesSameDebit(as: empty, purpose: " "), "an empty purpose takes the default")
        empty.defaultPurpose = "Anders"
        XCTAssertTrue(other.givesSameDebit(as: empty, purpose: " "))
        for (name, kept, change) in changes where ["IBAN", "note"].contains(name) {
            for moment in ["built", "being built", "closed"] {
                model.openCollection()
                var changed = model.mandates
                change(&changed[try XCTUnwrap(changed.firstIndex { $0.id == model.collectionLines[0].id })])
                model.buildCollection(dueDate: due)
                if moment == "being built" { model.refreshCollectionLines(from: changed, of: changed[0].accountId) }
                await settle()
                if moment != "being built" {
                    XCTAssertFalse(model.collectionFiles.isEmpty, "control: \(name)")
                    model.showCollectionSheet = moment == "built"
                    model.refreshCollectionLines(from: changed, of: changed[0].accountId)
                    if moment == "closed" { model.reopenCollection() }
                }
                XCTAssertEqual(!model.collectionFiles.isEmpty, kept, "\(name), \(moment)")
                // only files the form had offered can be at the bank already
                XCTAssertEqual(model.mandateError, kept ? nil : AppModel.collectionFilesOutdated, "\(name), \(moment)")
                XCTAssertEqual(model.droppedFilesMayBeHandedIn, !kept && moment != "being built", "\(name), \(moment)")
                XCTAssertTrue(model.collectionLines[0].included, "\(name): the tick stays")
            }
        }
    }

    /// Deleted on another device, or with a new reference (a new mandate there): neither a line nor a file stays.
    func testAMandateGoneElsewhereLeavesTheForm() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        let before = model.collectionLines.map(\.id), gone = before[0], account = model.collectionLines[0].mandate.accountId
        model.refreshCollectionLines(from: [], of: account + 1)
        XCTAssertEqual(model.collectionLines.map(\.id), before, "another account's page says nothing about these")
        XCTAssertFalse(model.collectionFiles.isEmpty, "control")

        try XCTUnwrap(model.vault).deleteMandate(id: gone)
        await model.reloadMandates()
        XCTAssertEqual(model.collectionLines.map(\.id), Array(before.dropFirst()))
        XCTAssertTrue(model.collectionFiles.isEmpty)
        XCTAssertEqual(model.mandateError, AppModel.collectionStatusChanged)
        XCTAssertTrue(model.droppedFilesMayBeHandedIn)
        // an attempt that fails (more than SEPA allows) does not push the warning aside
        let amount = model.collectionLines[0].amountText
        model.collectionLines[0].amountText = "1000000000,00"
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        XCTAssertTrue(model.collectionFiles.isEmpty)
        XCTAssertNotNil(model.mandateError)
        XCTAssertNotEqual(model.mandateError, AppModel.collectionStatusChanged, "control, the failure is told")
        XCTAssertTrue(model.droppedFilesMayBeHandedIn)
        model.collectionLines[0].amountText = amount
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        XCTAssertFalse(model.collectionFiles.isEmpty, "the others can go out")
        XCTAssertNil(model.mandateError)
        let form = { try DrawnContent(CollectionSheet().environment(self.model).frame(width: 900, height: 700)) }
        XCTAssertTrue(try form().contains(AppModel.collectionFilesHandedIn), "still said next to the new files")
        // nor does a submission that did not go out (no PIN, no network): the files are still offered
        model.failDebitRun(CoreError.Network(message: "Netz"))
        XCTAssertFalse(model.collectionFiles.isEmpty, "control")
        XCTAssertNotNil(model.mandateError)
        XCTAssertTrue(try form().contains(AppModel.collectionFilesHandedIn))
        model.markCollected(model.collectionFiles, dueDate: Date())
        await settle()
        XCTAssertFalse(model.droppedFilesMayBeHandedIn, "marked: done")

        model.droppedFilesMayBeHandedIn = true
        model.openCollection()
        XCTAssertFalse(model.droppedFilesMayBeHandedIn, "another collection")
        XCTAssertNil(model.mandateError)
        XCTAssertFalse(try form().contains(AppModel.collectionFilesHandedIn))
    }

    /// The core refuses after the login because a mandate changed: the files must not be saved or marked either.
    func testFilesRefusedByTheCoreAreGoneWhenTheFormComesBack() async throws {
        await model.reloadMandates()
        for (error, kept) in [(CoreError.BankingBlocked(message: "Status"), false), (CoreError.Network(message: "Netz"), true)] {
            model.openCollection()
            model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
            await settle()
            XCTAssertFalse(model.collectionFiles.isEmpty, "control")
            model.showCollectionSheet = false
            model.failDebitRun(error)
            XCTAssertTrue(model.showCollectionSheet)
            XCTAssertEqual(!model.collectionFiles.isEmpty, kept, "\(error)")
            XCTAssertEqual(model.droppedFilesMayBeHandedIn, !kept, "\(error)")
        }
    }

    /// Only the unclear file goes; with others left the message names it.
    func testAnUnclearOutcomeKeepsTheOtherFiles() async throws {
        await model.reloadMandates()
        for single in [true, false] {
            model.openCollection()
            if single { for i in model.collectionLines.indices.dropFirst() { model.collectionLines[i].included = false } }
            model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
            await settle()
            XCTAssertEqual(model.collectionFiles.count == 1, single, "control")
            let files = model.collectionFiles
            model.debitOutcomeUnknown(reason: "")
            XCTAssertEqual(model.collectionFiles, Array(files.dropFirst()))
            XCTAssertFalse(model.droppedFilesMayBeHandedIn)
            XCTAssertEqual(model.mandateError?.contains(files[0].fileName), !single)
            let ticked = Set(model.collectionLines.filter(\.included).map(\.id))
            XCTAssertEqual(ticked, Set(files.dropFirst().flatMap(\.mandateIds)))
            guard !single else { continue }
            // another one, and then the day passes: the message speaks of a list only while there is one
            model.debitOutcomeUnknown(reason: "")
            XCTAssertTrue(model.mandateError?.contains(files[1].fileName) == true && model.collectionFiles.count == 1)
            model.collectionFiles = files
            model.collectionDue = Date(timeIntervalSinceNow: -86_400)
            model.debitOutcomeUnknown(reason: "")
            XCTAssertTrue(model.collectionFiles.isEmpty)
            XCTAssertEqual(model.mandateError?.contains(files[0].fileName), false)
        }
    }

    /// Files handed in by hand are marked one by one (#4390): the others were not, or their outcome is unclear.
    func testMarkingOneFileKeepsTheOthers() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        let files = model.collectionFiles
        XCTAssertEqual(files.count, 3, "control")
        for (n, file) in files.enumerated() {
            model.markCollected([file], dueDate: model.collectionDue)
            await settle()
            await model.reloadMandates()
            XCTAssertNil(model.mandateError)
            let marked = Set(model.mandates.filter { $0.lastCollected == DateText.iso(model.collectionDue) }.map(\.id))
            XCTAssertEqual(marked, Set(files.prefix(n + 1).flatMap(\.mandateIds)))
            XCTAssertEqual(model.collectionFiles, Array(files.dropFirst(n + 1)))
            XCTAssertEqual(model.showCollectionSheet, n < 2, "closed with the last one")
        }
    }

    /// Cancelled too late: the form does not come back, so the notice speaks of the files that were not sent.
    func testTheCancelNoticeAsksWhetherTheOtherFilesWereUploaded() {
        for outcome in [CancelOutcome.cancellationUnknown(reason: "R"), .cancellationFailed(reason: "R")] {
            for unsent in [true, false] {
                let notice = UnconfirmedTransferCancel(outcome: outcome, debit: true, unsentFiles: unsent)
                XCTAssertEqual(notice.message.contains("welche selbst bei der Bank eingereicht"), unsent, notice.message)
            }
        }
    }

    /// The day passed while the form was away: its files go, and the user may have uploaded them.
    func testFilesForAPastDayAreDroppedWithTheHint() async throws {
        await model.reloadMandates()
        for (offset, dropped) in [(5, false), (-1, true)] {
            model.openCollection()
            model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
            await settle()
            XCTAssertFalse(model.collectionFiles.isEmpty, "control")
            model.collectionDue = Calendar.current.date(byAdding: .day, value: offset, to: Date())!
            model.reopenCollection()
            XCTAssertEqual(model.collectionFiles.isEmpty, dropped)
            XCTAssertEqual(model.droppedFilesMayBeHandedIn, dropped)
        }
    }

    func testAFailedMarkingKeepsTheFormAndItsFilesOpen() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        let files = model.collectionFiles.count
        XCTAssertGreaterThan(files, 0)
        // the core refuses a year with five digits
        model.droppedFilesMayBeHandedIn = true
        model.markCollected(model.collectionFiles, dueDate: Date(timeIntervalSince1970: 300_000_000_000))
        await settle()
        XCTAssertNotNil(model.mandateError)
        XCTAssertTrue(model.droppedFilesMayBeHandedIn, "the files are still there")
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertEqual(model.collectionFiles.count, files)

        model.markCollected(model.collectionFiles, dueDate: Date())
        await settle()
        XCTAssertNil(model.mandateError)
        XCTAssertFalse(model.showCollectionSheet)
    }

    /// The mandate got another reference and a new one took the old: saving the mandate as the form knows it is
    /// refused, marking it is not (#4406).
    func testTheLastCollectionSwitchesTheMandateOffInOneStep() async throws {
        await model.reloadMandates()
        let mia = try XCTUnwrap(model.mandates.first { $0.active && $0.nextSequence == "RCUR" })
        model.openCollection()
        for i in model.collectionLines.indices {
            model.collectionLines[i].included = model.collectionLines[i].id == mia.id
            model.collectionLines[i].lastCollection = model.collectionLines[i].id == mia.id
        }
        model.buildCollection(dueDate: Date())
        await settle()
        XCTAssertEqual(model.collectionFiles.map(\.sequence), ["FNAL"], model.mandateError ?? "")
        var renamed = MandateDraft(mia), other = MandateDraft(mia)
        renamed.reference = "M-ANDERS"
        other.name = "Neu Mitglied"
        let vault = try XCTUnwrap(model.vault)
        _ = try vault.saveMandate(id: mia.id, input: renamed.input)
        _ = try vault.saveMandate(id: nil, input: other.input)

        model.markCollected(model.collectionFiles, dueDate: Date())
        await settle()
        XCTAssertFalse(model.showCollectionSheet, model.mandateError ?? "")
        let marked = try vault.listMandates(accountId: mia.accountId).first { $0.id == mia.id }
        XCTAssertEqual(marked?.active, false)
        XCTAssertEqual(marked?.lastCollected, DateText.iso(Date()))

        // by hand it is refused, and that is told
        model.showBookingSheet = true
        model.setMandateActive(mia, false)
        await settle()
        XCTAssertNotNil(model.mandateError)
        XCTAssertFalse(model.showBookingSheet, "the details would cover it on the iPhone")

        // the answer comes after the vault was left: not told in the next one
        model.mandateError = nil
        model.setMandateActive(mia, false)
        model.markCollected([], dueDate: Date())
        model.releaseVaultState()
        await settle()
        XCTAssertNil(model.mandateError)
    }

    /// Nothing was stored, so the form must not close as if it had been.
    func testMarkingWithoutAnOpenVaultKeepsTheForm() async throws {
        await model.reloadMandates()
        model.openCollection()
        model.buildCollection(dueDate: Date())
        await settle()
        model.releaseVaultState()
        model.markCollected(model.collectionFiles, dueDate: Date())
        await settle()
        XCTAssertNotNil(model.mandateError)
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertFalse(model.collectionFiles.isEmpty)
    }

    private func day(_ offset: Int) -> String {
        DateText.iso(Calendar.current.date(byAdding: .day, value: offset, to: Date())!)
    }

    /// Records a collection of the mandate as the submission does, then opens the form.
    private func openCollection(after collected: [(reference: String, due: String)]) async throws {
        await model.reloadMandates()
        for c in collected {
            let id = try XCTUnwrap(model.mandates.first { $0.reference == c.reference }).id
            _ = try await model.vaultOffMain { try $0.markCollected(mandateIds: [id], dueDate: c.due) }
        }
        await model.reloadMandates()
        model.openCollection()
    }

    private var ticked: Set<String> { Set(model.collectionLines.filter(\.included).map(\.mandate.reference)) }

    func testAMandateSubmittedAndNotYetDueStartsUnticked() async throws {
        try await openCollection(after: [("M-2025-014", day(5)), ("M-2024-001", day(0))])
        XCTAssertEqual(model.collectionLines.count, 3, "the mandates stay in the list")
        XCTAssertEqual(ticked, ["M-2025-020"], "due in five days and due today are both still open")
    }

    func testAMandateWithAPastDueDateStartsTicked() async throws {
        try await openCollection(after: [("M-2025-014", day(-1))])
        XCTAssertEqual(ticked, ["M-2024-001", "M-2025-014", "M-2025-020"])
    }

    func testASubmittedMandateCanBeTickedByHand() async throws {
        try await openCollection(after: [("M-2024-001", day(5)), ("M-2025-014", day(5)), ("M-2025-020", day(5))])
        XCTAssertEqual(ticked, [], "nothing is collected again unasked")
        let i = try XCTUnwrap(model.collectionLines.firstIndex { $0.mandate.reference == "M-2025-014" })
        model.collectionLines[i].included = true
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 10, to: Date())!)
        await settle()
        XCTAssertNil(model.mandateError, model.mandateError ?? "")
        XCTAssertEqual(model.collectionFiles.map(\.mandateIds), [[model.collectionLines[i].mandate.id]])
    }

    /// The core sets `unclearDue` when a submission ends without a clear answer (`direct_debit_unclear.rs`).
    func testAMandateWithAnUnclearCollectionStartsUntickedAndSaysWhy() async throws {
        await model.reloadMandates()
        let i = try XCTUnwrap(model.mandates.firstIndex { $0.reference == "M-2025-014" })
        model.mandates[i].unclearDue = day(5)
        model.openCollection()
        XCTAssertEqual(ticked, ["M-2024-001", "M-2025-020"])
        let line = try XCTUnwrap(model.collectionLines.first { $0.mandate.reference == "M-2025-014" })
        XCTAssertEqual(line.mandate.openCollectionHint,
                       String(localized: "Status unklar, bitte bei der Bank prüfen (fällig am \(DateText.medium(day(5))))"))
        // still the user's choice
        let l = try XCTUnwrap(model.collectionLines.firstIndex { $0.id == line.id })
        model.collectionLines[l].included = true
        XCTAssertEqual(ticked, ["M-2024-001", "M-2025-014", "M-2025-020"])
    }

    /// The form comes back after the submission: its rows say what became of them.
    func testTheReturningFormShowsTheHintAndKeepsItsEntries() async throws {
        await model.reloadMandates()
        model.openCollection()
        let i = try XCTUnwrap(model.collectionLines.firstIndex { $0.mandate.reference == "M-2025-014" })
        model.collectionLines[i].amountText = "7,00"
        let id = model.collectionLines[i].id, due = day(5)
        // what the core stores for an unclear outcome
        _ = try await model.vaultOffMain { try $0.setSetting(key: "mandate.unclear.\(id)", value: "\(due) 1 open") }
        model.debitOutcomeUnknown(reason: "")
        XCTAssertTrue(model.showCollectionSheet)
        XCTAssertNil(model.collectionLines[i].mandate.openCollectionHint, "control: not loaded yet")
        await model.reloadMandates()  // the page does it for the new `mandatesVersion`
        XCTAssertEqual(model.collectionLines.compactMap(\.mandate.openCollectionHint).count, 1)
        XCTAssertNotNil(model.collectionLines[i].mandate.openCollectionHint)
        XCTAssertEqual(model.collectionLines[i].amountText, "7,00")
    }

    func testTheHintNamesTheUnclearCollectionBeforeAnAcceptedOne() async throws {
        await model.reloadMandates()
        var mandate = try XCTUnwrap(model.mandates.first { $0.reference == "M-2025-014" })
        (mandate.lastCollected, mandate.unclearDue) = (day(-1), nil)
        XCTAssertNil(mandate.openCollectionHint, "past and settled")
        mandate.lastCollected = day(3)
        XCTAssertEqual(mandate.openCollectionHint, String(localized: "bereits eingereicht, fällig am \(DateText.medium(day(3)))"))
        mandate.unclearDue = day(-1)
        XCTAssertEqual(mandate.openCollectionHint, String(localized: "bereits eingereicht, fällig am \(DateText.medium(day(3)))"),
                       "the page stayed open past the due date")
        mandate.unclearDue = day(5)
        XCTAssertEqual(mandate.openCollectionHint,
                       String(localized: "Status unklar, bitte bei der Bank prüfen (fällig am \(DateText.medium(day(5))))"))
    }

    /// The core refuses to collect it again, and one such line would keep the others from getting their files.
    func testAOneOffMandateAlreadyCollectedStartsUntickedAndSaysWhy() async throws {
        await model.reloadMandates()
        let once = "M-2025-014"
        var draft = MandateDraft(try XCTUnwrap(model.mandates.first { $0.reference == once }))
        draft.oneOff = true
        let (id, input) = (draft.id, draft.input)
        _ = try await model.vaultOffMain { try $0.saveMandate(id: id, input: input) }
        try await openCollection(after: [])
        XCTAssertTrue(ticked.contains(once), "control: not collected yet")
        try await openCollection(after: [(once, day(-1)), ("M-2024-001", day(-1))])
        XCTAssertEqual(ticked, ["M-2024-001", "M-2025-020"], "control: the others are")
        func hint() -> String? { model.collectionLines.first { $0.mandate.reference == once }?.mandate.openCollectionHint }
        XCTAssertEqual(hint(), String(localized: "Einmalmandat, bereits eingezogen am \(DateText.medium(day(-1)))"))
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 10, to: Date())!)
        await settle()
        XCTAssertNil(model.mandateError, model.mandateError ?? "")
        XCTAssertFalse(model.collectionFiles.isEmpty)
        // not due yet: the hint every mandate gets
        try await openCollection(after: [(once, day(5))])
        XCTAssertFalse(ticked.contains(once))
        XCTAssertEqual(hint(), String(localized: "bereits eingereicht, fällig am \(DateText.medium(day(5)))"))
    }

    /// The collection arrives in the vault without the app's own actions, as from an iCloud merge.
    func testACollectionFromAnotherDeviceStartsUntickedOnTheOpenPage() async throws {
        model.sidebarSelection = .directDebits
        await model.reloadMandates()
        let id = try XCTUnwrap(model.mandates.first { $0.reference == "M-2025-014" }).id, due = day(5)
        _ = try await model.vaultOffMain { try $0.markCollected(mandateIds: [id], dueDate: due) }
        let version = model.mandatesVersion
        model.reloadAllInBackground()
        for _ in 0..<300 where model.mandates.first(where: { $0.id == id })?.lastCollected != due {
            try await Task.sleep(for: .milliseconds(10))
        }
        model.openCollection()
        XCTAssertEqual(ticked, ["M-2024-001", "M-2025-020"])
        XCTAssertEqual(model.mandatesVersion, version, "a new version would reset a creditor ID being typed")
    }

    func testArrowKeysMoveTheMandateSelection() async throws {
        await model.reloadMandates()
        let ids = model.mandates.map(\.id)
        model.moveMandateSelection(1)
        XCTAssertEqual(model.selectedMandateID, ids[0])
        model.moveMandateSelection(-1)
        XCTAssertEqual(model.selectedMandateID, ids[0])
        model.selectedMandateID = ids.last
        model.moveMandateSelection(1)
        XCTAssertEqual(model.selectedMandateID, ids.last)
    }

    func testExportAndPain008ImportRoundTrip() async throws {
        await model.reloadMandates()
        model.exportMandates()
        await settle()
        XCTAssertTrue(model.showMandateExport)
        let csv = String(data: model.mandateExport.data, encoding: .utf8) ?? ""
        XCTAssertTrue(csv.hasPrefix("Name;IBAN;"))
        XCTAssertEqual(csv.split(separator: "\n").count, 5)  // header + 4 mandates

        // a file of this account's own collection can be imported again
        model.openCollection()
        model.buildCollection(dueDate: Calendar.current.date(byAdding: .day, value: 5, to: Date())!)
        await settle()
        let file = try XCTUnwrap(model.collectionFiles.first { $0.sequence == "FRST" })
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("test-\(UUID().uuidString).xml")
        try file.xml.write(to: url, atomically: true, encoding: .utf8)
        defer { try? FileManager.default.removeItem(at: url) }
        model.importMandateFile(url)
        await settle()
        XCTAssertNil(model.mandateError, model.mandateError ?? "")
        XCTAssertNotNil(model.mandateNote)
    }
}
