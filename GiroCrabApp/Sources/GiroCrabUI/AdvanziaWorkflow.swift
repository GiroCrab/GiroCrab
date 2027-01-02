import Foundation
import GiroCrabCore

/// Owns the job independently of any dialog. Closing a prompt never recreates a login.
@MainActor
@Observable
final class AdvanziaWorkflow {
    enum Phase: CaseIterable { case preparing, signingIn, credentials, sms, app, authorizing, importing, statements, failed, finished }
    private(set) var phase = Phase.preparing
    private(set) var session: (any AdvanziaSessionDriving)?
    private(set) var error: String?
    /// Why the last try to go on was refused; beside `error`, whose reason or instruction still holds.
    private var refused = false
    /// Gone by itself once the order has ended.
    var refusal: String? { refused ? model?.advanziaRefusal : nil }
    private(set) var submittingCode = false
    var showPrompt = false
    var showBrowser = false
    var target: Int64 = -1
    let connection: BankConnection
    private weak var model: AppModel?
    private let pin: VaultPin
    private let statementAccount: Int64?
    private let months: UInt8
    let refreshAccountID: Int64?
    private let makeSession: @MainActor (AdvanziaProfile, VaultPin, String?) -> any AdvanziaSessionDriving
    private let keychain: AdvanziaKeychainClient
    private var initialPassword: String?
    private var task: Task<Void, Never>?
    private var codeTask: Task<Void, Never>?
    private var automatic = AdvanziaAutomaticImport()
    private var stopped = false
    private var submittedCode = false
    private var authorizationTicks = 0
    private var stalledTicks = 0
    private var credentialTicks = 0
    private var formAppeared = false
    private var rejectionShown = false
    private var previousAuthentication = AdvanziaAuthentication.loading
    var candidates: [Account] {
        let legacy = session?.profile.legacyAccountId
        let kind = session?.profile.portalKind.accountKind ?? .creditCard
        return model?.accountsByID.values.filter {
            if let legacy { return $0.id == legacy && $0.connectionId == connection.id }
            return $0.kind == kind && $0.connectionId == nil && $0.currency == "EUR" && !$0.isArchived
        }.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending } ?? []
    }
    var needsAccountChoice: Bool { statementAccount == nil && session?.profile.hasAccount == false && target < 0 }
    var browser: PortalBrowser? { session?.portal }
    var active: Bool { !stopped && model?.isCurrent(pin) == true }
    var canSubmitCode: Bool { active && phase == .sms && !submittingCode }
    /// Not while the page cannot be read: the session takes a password only for a form it sees.
    var canSubmitPassword: Bool {
        active && phase == .credentials && !submittingCode
            && (previousAuthentication == .credentials || previousAuthentication == .rejected)
    }
    /// No order runs beside it (`fetchUsesBankDialog`): from its creation on, also while it waits for a code behind a
    /// closed prompt. A failed one waits for the user for good, so it does not count; only `mayRun` brings it back.
    var usesBank: Bool { active && phase != .failed && phase != .finished }
    private var canAdvance: Bool { usesBank && !submittingCode }

    init(connection: BankConnection, model: AppModel, pin: VaultPin,
         password: String? = nil, statementAccount: Int64? = nil, months: UInt8 = 0,
         refreshAccountID: Int64? = nil, keychain: AdvanziaKeychainClient = .system,
         makeSession: @escaping @MainActor (AdvanziaProfile, VaultPin, String?) -> any AdvanziaSessionDriving = {
             AdvanziaBrowserSession(profile: $0, pin: $1, savedPassword: $2)
         }) {
        self.connection = connection; self.model = model; self.pin = pin
        self.initialPassword = password
        self.statementAccount = statementAccount; self.months = months
        self.refreshAccountID = refreshAccountID
        self.keychain = keychain; self.makeSession = makeSession
    }
    func start() {
        guard task == nil, active else { return }
        guard mayRun() else { cancel(); return }  // nothing would start it later
        task = Task { [weak self] in await self?.run() }
    }
    private func run() async {
        do {
            let id = connection.id
            let refreshAccountID = refreshAccountID
            let profile = try await pin.run { vault in
                let profile = try vault.advanziaProfile(connectionId: id)
                if let refreshAccountID {
                    guard profile.hasAccount, profile.bankAccountId != nil, !profile.portalKind.isSavings,
                          AppModel.refreshableAdvanziaCard(refreshAccountID, connectionID: id, in: try vault.listAccounts())
                    else { throw AdvanziaBrowserError(code: "ACCOUNT") }
                }
                return profile
            }
            let keychain = keychain, profileID = profile.profileId
            let password: String?
            do {
                if let supplied = initialPassword { password = supplied; initialPassword = nil }
                else { password = try await Task.detached { try AdvanziaLocalSecrets.read(profileID, using: keychain) }.value }
            }
            catch {
                password = nil
                self.error = String(localized: "Das gespeicherte Passwort ist nicht verfügbar. Öffnen Sie die Bankseite oder prüfen Sie die Zugangseinstellungen.")
                showPrompt = true
            }
            guard active, !Task.isCancelled else { return }
            session = makeSession(profile, pin, password)
            if candidates.isEmpty && profile.legacyAccountId == nil { target = 0 }
            if needsAccountChoice { showPrompt = true }
            phase = .signingIn
            while active && !Task.isCancelled {
                await advance()
                if phase == .finished || stopped { return }
                try await Task.sleep(for: .seconds(1))
            }
        } catch is CancellationError { }
        catch let e as AdvanziaBrowserError { fail(AdvanziaSecurity.errorMessage(e.code)) }
        catch { fail(String(localized: "Advanzia konnte nicht vorbereitet werden. Bitte den Abruf erneut starten.")) }
        if !stopped && !active { cancel() }
    }
    /// One tick is also used by fictional session drivers in regression tests.
    func advance() async {
        guard canAdvance, let session else { return }
        await session.tick(loginName: connection.loginName)
        // a code sent during the tick makes its answer outdated, and may have failed: that must stay
        guard canAdvance, !Task.isCancelled else { return }
        if let failure = session.error { fail(failure); return }
        if session.ready {
            stalledTicks = 0
            guard !needsAccountChoice else { showPrompt = true; return }
            guard automatic.claim(ready: true, targetSelected: true) else { return }
            if statementAccount == nil { await importCapture(session) }
            else { await finishStatements(session) }
            return
        }
        stalledTicks += 1
        if needsAccountChoice { showPrompt = true }
        let auth = session.authentication
        // `.unknown` can be a page that could not be read just now, and the bank may take its notice
        // away while the form stays: neither is progress.
        if rejectionShown && ![.rejected, .unknown, .credentials].contains(auth) { rejectionShown = false; error = nil }
        switch auth {
        case .sms:
            if submittedCode {
                phase = .authorizing; authorizationTicks += 1
                if authorizationTicks >= 15 {
                    submittedCode = false; phase = .sms; showPrompt = true
                    self.error = String(localized: "Die SMS-Freigabe wurde noch nicht bestätigt. Prüfen Sie den Code oder öffnen Sie die Bankseite.")
                }
            } else { phase = .sms; showPrompt = true }
        case .app:
            phase = .app
            // A dismissed app hint stays dismissed while the same challenge waits.
            if previousAuthentication != .app { showPrompt = true }
        case .credentials where rejectionShown:
            stalledTicks = 0 // waits for the user, as below
            // back from "Bankseite öffnen" after a timeout: the password field and the reason return
            if phase != .credentials { showRejection() }
        case .credentials:
            phase = .signingIn
            // A slow page must not use up the time for the form. Only once: a page that keeps
            // switching between loading and form still times out.
            if !formAppeared { formAppeared = true; stalledTicks = 0 }
            // Give saved credentials time to submit, counted from when the form appears
            // (not while the page loads); never resubmit them in a loop.
            // One unreadable tick in between is still the same form.
            if ![.credentials, .unknown, .rejected].contains(previousAuthentication) { credentialTicks = 0 }
            credentialTicks += 1
            if credentialTicks >= 8 { phase = .credentials; showPrompt = true }
        case .rejected:
            if submittedCode {
                submittedCode = false
                fail(String(localized: "Advanzia hat die Anmeldung oder den Code abgelehnt. Prüfen Sie die Bankseite; GiroCrab wiederholt die Eingabe nicht automatisch."))
            } else {
                // Waits for the user, not for the bank: the timeout must not replace the reason.
                stalledTicks = 0
                showRejection()
            }
        // The password field stays while the page cannot be read; `canSubmitPassword` holds it back.
        case .unknown where phase == .credentials: break
        case .loading, .method, .unknown:
            phase = submittedCode ? .authorizing : .signingIn
        }
        previousAuthentication = auth
        if stalledTicks >= 120 {
            fail(String(localized: "Die Advanzia-Anmeldung wartet zu lange. Öffnen Sie die Bankseite, um die Freigabe zu prüfen."))
        } else if stalledTicks >= 20 && auth == .unknown {
            fail(String(localized: "Die Advanzia-Anmeldung konnte nicht automatisch fortgesetzt werden. Bei Bedarf können Sie die Bankseite öffnen."))
        }
    }
    func submitCode(_ code: String) {
        guard canSubmitCode, let session, code.range(of: "^[0-9]{4,10}$", options: .regularExpression) != nil else { return }
        submittingCode = true; error = nil
        codeTask = Task { [weak self] in
            guard let self else { return }
            defer { submittingCode = false; codeTask = nil }
            do {
                try await session.submitSMS(code)
                guard active, !Task.isCancelled else { return }
                submittedCode = true; authorizationTicks = 0; phase = .authorizing
            } catch {
                guard active, !Task.isCancelled else { return }
                self.error = String(localized: "Der SMS-Code konnte nicht sicher übermittelt werden. Bitte die Bankseite öffnen und dort bestätigen.")
                phase = .failed; showPrompt = true
            }
        }
    }
    func submitPassword(_ password: String) {
        guard canSubmitPassword, !password.isEmpty, let session else { return }
        submittingCode = true; error = nil; rejectionShown = false
        codeTask = Task { [weak self] in
            guard let self else { return }
            defer { submittingCode = false; codeTask = nil }
            do {
                try await session.submitCredentials(loginName: connection.loginName, password: password)
                guard active, !Task.isCancelled else { return }
                stalledTicks = 0; credentialTicks = 0; phase = .signingIn
            } catch {
                guard active, !Task.isCancelled else { return }
                self.error = String(localized: "Das Passwort konnte nicht sicher übermittelt werden. Sie können es erneut versuchen oder die Bankseite öffnen.")
                credentialTicks = 8 // the field stays, saved credentials had their time
                phase = .credentials; showPrompt = true
            }
        }
    }
    private func importCapture(_ session: any AdvanziaSessionDriving) async {
        phase = .importing; error = nil
        if !showBrowser { showPrompt = false }
        do {
            if refreshAccountID != nil,
               session.profile.bankAccountId == nil || session.profile.bankAccountId != session.accountID {
                throw AdvanziaBrowserError(code: "ACCOUNT")
            }
            let capture = try await session.collect()
            try Task.checkCancellation()
            guard active, let account = session.accountID else { throw AdvanziaBrowserError(code: "ACCOUNT") }
            let id = connection.id, profileID = session.profile.profileId
            let selected: Int64? = !session.profile.hasAccount && target > 0 ? target : nil
            let summary: SyncSummary
            if let details = capture.details, let transactions = capture.transactions {
                summary = try await pin.run { try $0.importAdvanziaTagesgeldCapture(connectionId: id,
                    bankAccountId: account, profileId: profileID, detailsJson: details,
                    transactionsJson: transactions, targetAccountId: selected) }
            } else {
                summary = try await pin.run { try $0.importAdvanziaCapture(connectionId: id,
                    bankAccountId: account, profileId: profileID, jsonBodies: capture.bodies,
                    balanceJsonNumber: capture.balance, targetAccountId: selected) }
            }
            await model?.advanziaDidImport(pin: pin)
            guard active, !Task.isCancelled else { return }
            let note = String(localized: "Advanzia: \(Int(summary.accountsUpdated)) Konten aktualisiert, \(Int(summary.transactionsImported)) neue Buchungen.")
            await finishStatements(session, after: note)
        } catch is CancellationError { }
        catch let e as AdvanziaBrowserError { fail(AdvanziaSecurity.errorMessage(e.code, portal: session.profile.portalKind)) }
        catch let e as CoreError {
            if case .InvalidInput(let message) = e { fail(message) }
            else { fail(String(localized: "Advanzia-Import abgebrochen. Bitte Konto-Zuordnung und Umsatzdaten prüfen; es wurden keine unvollständigen Daten übernommen.")) }
        } catch { fail(String(localized: "Advanzia konnte nicht sicher abgerufen werden. Bitte die Bankseite prüfen.")) }
    }
    /// The capture has committed before any document work starts. Each valid PDF
    /// commits separately, so an interrupted download leaves it available.
    private func finishStatements(_ session: any AdvanziaSessionDriving, after note: String? = nil) async {
        phase = .statements
        if !showBrowser { showPrompt = false }
        var added = 0, failed = 0
        var attempted = false
        var completed = false
        var handedIn = false  // a PDF reached the vault, stored or as a copy that got its account (#4111)
        defer {
            if let model, model.isCurrent(pin), attempted || failed > 0 {
                let outcome: SyncLogOutcome = failed == 0 ? .ok : (added > 0 ? .partial : .error)
                // closed on the way: what was stored until then stays (#4114)
                let interrupted: SyncLogOutcome = added > 0 ? .partial : .cancelled
                model.logSync(connectionID: connection.id, source: .statements, outcome: completed ? outcome : interrupted,
                              message: statementResult(added: added, failed: failed))
                if handedIn { model.documentsVersion += 1 }
            }
        }
        do {
            if let browser = session.portal, let account = session.accountID {
                let id = connection.id, profile = session.profile.profileId
                let portal = session.profile.portalKind
                let target = statementAccount, period: UInt8 = note == nil ? months : 24
                let enabled = try await pin.run { try $0.advanziaStatementsEnabled(connectionId: id,
                    bankAccountId: account, profileId: profile, targetAccountId: target) }
                guard active, !Task.isCancelled else { return }
                if enabled {
                    attempted = true
                    let listing = try await AdvanziaBrowserSession.statementResponse(browser: browser, account: account, portal: portal)
                    let pending = try await pin.run { try $0.pendingAdvanziaStatements(connectionId: id,
                        bankAccountId: account, profileId: profile, targetAccountId: target, listing: listing, months: period) }
                    for (index, statement) in pending.enumerated() {
                        guard active, !Task.isCancelled else { return }
                        do {
                            let bytes = try await AdvanziaBrowserSession.statementResponse(browser: browser,
                                account: account, document: statement.id, portal: portal)
                            guard active, !Task.isCancelled else { return }
                            let stored = try await pin.run { try $0.importAdvanziaStatement(connectionId: id,
                                bankAccountId: account, profileId: profile, targetAccountId: target, statement: statement,
                                pdfBase64: bytes) }
                            handedIn = true
                            if stored { added += 1 }
                        } catch is CancellationError { return }
                        catch let error as AdvanziaBrowserError where ["AUTH", "ACCOUNT", "TIMEOUT"].contains(error.code) {
                            failed += pending.count - index
                            break
                        } catch { failed += 1 }
                    }
                }
            }
        } catch is CancellationError { return }
        catch { failed += 1 }
        completed = true // everything is loaded: closing the window now cancels nothing (#4114)
        guard active, !Task.isCancelled else { return }
        let result = attempted || failed > 0 ? statementResult(added: added, failed: failed) : nil
        model?.toast = [note, result ?? (note == nil ? String(localized: "Dokumentenabruf aus") : nil)]
            .compactMap { $0 }.joined(separator: " · ")
        automatic.finish(success: true); phase = .finished
        cancel()
    }

    private func statementResult(added: Int, failed: Int) -> String {
        let imported = added > 0 ? String(localized: "\(added) neue Kontoauszüge")
            : String(localized: "Keine neuen Kontoauszüge")
        guard failed > 0 else { return imported }
        let retry = String(localized: "\(failed) Kontoauszüge konnten nicht geladen werden – beim nächsten Abruf erneut versuchen.")
        return imported + " · " + retry
    }

    private func showRejection() {
        phase = .credentials; showPrompt = true; rejectionShown = true
        error = String(localized: "Advanzia hat die Anmeldung abgelehnt. Bitte das Passwort prüfen und erneut bestätigen.")
    }
    private func fail(_ message: String) {
        guard active else { return }
        phase = .failed; error = message; showPrompt = true
        automatic.finish(success: false)
    }
    func resumeInBrowser() {
        guard active, phase != .failed || mayRun() else { return }
        showBrowser = true; showPrompt = true
        if phase == .failed { phase = .signingIn; automatic.retry(); stalledTicks = 0; credentialTicks = 0; formAppeared = false; submittedCode = false }
    }
    /// Asked by whatever sets it going. During an order it stays as it is and says so in its prompt too, which covers the toast.
    private func mayRun() -> Bool {
        refused = model?.canRunAdvanzia(connection) != true
        return !refused
    }
    func restart() {
        guard mayRun(), let model else { return }  // else this one stays, to try again later
        pause(in: model).start?()
    }
    /// Ends it. What it returns begins from the start, with a new login at the bank.
    func pause(in model: AppModel) -> RequestedFetch {
        cancel()
        let targets = SyncTargets(statementsAccountID: statementAccount, advanziaAccountID: refreshAccountID)
        return RequestedFetch(login: connection.id, targets: targets, vaultRevision: model.vaultRevision) {
            [weak model, connection, statementAccount, months, refreshAccountID] in
            model?.startAdvanzia(connection, by: .app, statementAccount: statementAccount, months: months,
                                 refreshAccountID: refreshAccountID)
        }
    }
    func cancel() {
        guard !stopped else { return }
        initialPassword = nil
        stopped = true; task?.cancel(); codeTask?.cancel(); session?.stop()
        showPrompt = false; showBrowser = false
        if model?.advanziaWorkflow === self { model?.advanziaWorkflow = nil }
    }
}
