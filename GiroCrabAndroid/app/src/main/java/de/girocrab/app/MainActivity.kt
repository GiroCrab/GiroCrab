package de.girocrab.app

import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.draw.scale
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.background

import android.app.LocaleManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.content.res.Resources
import android.os.Build
import android.os.SystemClock
import android.provider.Settings
import android.os.Bundle
import java.util.Locale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.sp
import android.os.LocaleList
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.filled.Delete
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import de.girocrab.app.ui.screens.BankAccess
import de.girocrab.app.model.Booking
import de.girocrab.app.ui.screens.AccountsAndWealthScreen
import de.girocrab.app.ui.screens.AccountEditSheet
import de.girocrab.app.ui.screens.AccountGroupsSheet
import de.girocrab.app.ui.screens.AccountsBadges
import de.girocrab.app.ui.screens.PortfolioAndAssetsScreen
import de.girocrab.app.ui.screens.SyncInteractionHost
import de.girocrab.app.ui.screens.AddBankDialog
import de.girocrab.app.ui.screens.connector
import de.girocrab.app.ui.screens.AnalyticsScreen
import de.girocrab.app.ui.screens.BookingDetailSheet
import de.girocrab.app.ui.screens.FileImportSheet
import de.girocrab.app.ui.screens.MAX_FILE_IMPORT_BYTES
import de.girocrab.app.ui.screens.ManualBookingRequest
import de.girocrab.app.ui.screens.ManualBookingSheet
import de.girocrab.app.ui.screens.OfflineAccountSheet
import de.girocrab.app.ui.screens.ImportPasswordDialog
import de.girocrab.app.ui.screens.RestoreQuestionDialog
import de.girocrab.app.ui.screens.RestoreKeyDialog
import de.girocrab.app.ui.screens.BookingStreamScreen
import de.girocrab.app.ui.screens.CategoryManagerDialog
import de.girocrab.app.ui.screens.DocumentsScreen
import de.girocrab.app.ui.screens.PaymentsScreen
import de.girocrab.app.ui.screens.RuleEditorDialog
import de.girocrab.app.ui.screens.SettingsScreen
import de.girocrab.app.ui.screens.SyncLogSheet
import de.girocrab.app.ui.screens.TagManagerDialog
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AccountBalanceWallet
import androidx.compose.material.icons.filled.Analytics
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.MoreHoriz
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Payments
import androidx.compose.material.icons.filled.Savings
import androidx.compose.material.icons.filled.ReceiptLong
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.TextButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.fragment.app.FragmentActivity
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import de.girocrab.app.model.Account
import de.girocrab.app.model.AnnouncementCenter
import de.girocrab.app.model.AppViewModel
import de.girocrab.app.model.LanguageChoice
import de.girocrab.app.model.OfflineAccountDraftScope
import de.girocrab.app.model.OfflineAccountVaultIdentity
import de.girocrab.app.ui.screens.OfflineAccountKindOption
import de.girocrab.app.model.VaultState
import de.girocrab.app.model.Scope
import de.girocrab.app.model.manualBookingSessionKey
import de.girocrab.app.model.nextManualBookingSession
import de.girocrab.app.model.safeDocumentFileName
import de.girocrab.app.security.AndroidCipherPrompt
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.ImportResult
import de.girocrab.app.security.ManagedVault
import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.UnlockResult
import de.girocrab.app.security.VaultKeyStore
import de.girocrab.app.security.VaultImporter
import de.girocrab.app.security.VaultUnlocker
import de.girocrab.app.ui.screens.BiometricLockScreen
import de.girocrab.app.ui.screens.AnnouncementsBanner
import de.girocrab.app.ui.screens.MergeVaultDialogs
import de.girocrab.app.ui.screens.DemoBanner
import de.girocrab.app.ui.screens.EmptyVaultCard
import de.girocrab.app.ui.theme.GiroCrabTheme
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged

enum class MainTab(val label: String, val icon: ImageVector) {
    Bookings("Umsätze", Icons.Default.ReceiptLong),
    Accounts("Konten", Icons.Default.AccountBalanceWallet),
    Analytics("Analysen", Icons.Default.Analytics),
    Payments("Zahlungen", Icons.Default.Payments),
    Portfolio("Vermögen", Icons.Default.Savings),
    Documents("Belege", Icons.Default.Description),
    More("Mehr", Icons.Default.MoreHoriz),
}

/**
 * Key of a tab's saved state in the destination-level [androidx.compose.runtime.saveable.SaveableStateHolder].
 * Contains the vault identity, so a different vault never restores the previous vault's filters
 * (the caller drops stale entries on vault change; a distinct key alone is not enough because
 * old entries would linger and could be restored by a later switch back).
 */
fun bookingsTabStateKey(vaultKey: String?, tab: MainTab): String = "tab-${tab.name}-${vaultKey ?: "none"}"

/** Primary bottom destinations chosen for #4264; the other areas stay reachable via the top bar. */
val MainBottomTabs = listOf(MainTab.Bookings, MainTab.Portfolio, MainTab.Payments, MainTab.Documents)

/** FragmentActivity (not ComponentActivity) because BiometricPrompt requires it. */
class MainActivity : FragmentActivity() {
    private val vm: AppViewModel by viewModels {
        object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T =
                AppViewModel(
                    hasLocalVault = VaultUnlocker.hasLocalVault(applicationContext.filesDir),
                    initialLanguage = storedLanguage(applicationContext),
                    announcementCenter = AnnouncementCenter(applicationContext),
                    vaultInstanceId = { OfflineAccountVaultIdentity.current(applicationContext) },
                ) as T
        }
    }

    /**
     * Die Sprachwahl liegt in den App-Einstellungen (wie iOS `AppleLanguages` im eigenen
     * Defaults-Bereich) und wird beim Aufbau der Activity auf die Ressourcen angewandt.
     */
    override fun attachBaseContext(newBase: Context) {
        val choice = storedLanguage(newBase)
        if (choice == LanguageChoice.SYSTEM) {
            // API 33+: switching back to System recreates the activity without resetting the
            // process-wide default set by an earlier explicit choice; clear it here.
            Locale.setDefault(newBase.resources.configuration.locales[0])
            super.attachBaseContext(newBase)
            return
        }
        val locale = Locale.forLanguageTag(choice)
        Locale.setDefault(locale)
        val config = Configuration(newBase.resources.configuration)
        config.setLocale(locale)
        super.attachBaseContext(newBase.createConfigurationContext(config))
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            GiroCrabTheme {
              val backup by vm.backup.collectAsStateWithLifecycle()
              Box(Modifier.fillMaxSize()) {
                GiroCrabRoot(
                    vm,
                    setSecure = ::setSecure,
                    onLanguage = ::applyLanguage,
                    onExportBackup = { password ->
                        if (vm.prepareBackupExport(password)) {
                            launchBackupPicker { exportLauncher.launch("GiroCrab-Sicherung.girocrab-backup") }
                        }
                    },
                    onRestoreBackup = {
                        if (vm.prepareBackupRestore()) {
                            launchBackupPicker { restoreLauncher.launch(arrayOf("*/*")) }
                        }
                    },
                    onImportFile = {
                        launchFileImportPicker {
                            fileImportLauncher.launch(
                                arrayOf(
                                    "text/*",
                                    "application/xml",
                                    "text/csv",
                                    "text/comma-separated-values",
                                    "*/*",
                                ),
                            )
                        }
                    },
                    onMergeVault = {
                        if (vm.prepareMerge()) launchMergePicker { mergeLauncher.launch(arrayOf("*/*")) }
                    },
                    onExportVault = { vault ->
                        vm.prepareVaultExport(vault)?.let { name ->
                            launchVaultExportPicker { vaultExportLauncher.launch(name) }
                        }
                    },
                    onExportCollectionFile = ::exportCollectionFile,
                    backupBusy = backup.busy,
                )
                GiroCrabIntro(
                    skip = intent?.getBooleanExtra("skip_intro", false) == true,
                    window = window,
                )
                backup.restoreFileName?.let { name ->
                    ImportPasswordDialog(
                        fileName = name,
                        onSubmit = { vm.restoreBackup(it) },
                        onDismiss = vm::cancelBackupRestore,
                    )
                }
                backup.restoreQuestion?.let { question ->
                    RestoreQuestionDialog(
                        question = question,
                        onConfirm = { vm.confirmRestore() },
                        onDismiss = vm::cancelBackupRestore,
                    )
                }
                backup.problem?.let { message ->
                    androidx.compose.material3.AlertDialog(
                        onDismissRequest = vm::clearBackupProblem,
                        title = { Text("Sicherung") },
                        text = { Text(message) },
                        confirmButton = {
                            androidx.compose.material3.TextButton(onClick = vm::clearBackupProblem) { Text("OK") }
                        },
                    )
                }
              }
            }
        }
    }

    private val exportLauncher = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        vm.finishBackupExport(uri, applicationContext)
    }

    private val restoreLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        vm.stageBackupRestore(uri, applicationContext)
    }

    private val vaultExportLauncher = registerForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        vm.finishVaultExport(uri, applicationContext)
    }

    private val fileImportLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        vm.stageFileImport(uri, applicationContext)
    }

    private val mergeLauncher = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        vm.stageMergeDocument(uri, applicationContext)
    }

    private val collectionExportLauncher = registerForActivityResult(ActivityResultContracts.CreateDocument("application/xml")) { uri ->
        // The file lives in the ViewModel: a recreated activity still resolves what was exported.
        vm.finishCollectionExport(uri, applicationContext, vm.takePendingCollectionExport())
    }

    private fun exportCollectionFile(file: DebitFile) {
        if (!vm.prepareCollectionExport(file)) return
        try {
            collectionExportLauncher.launch(file.fileName)
        } catch (_: ActivityNotFoundException) {
            vm.collectionExportPickerUnavailable()
        }
    }

    private fun launchBackupPicker(launch: () -> Unit) {
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            vm.backupPickerUnavailable()
        }
    }

    private fun launchVaultExportPicker(launch: () -> Unit) {
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            vm.vaultExportPickerUnavailable()
        }
    }

    private fun launchFileImportPicker(launch: () -> Unit) {
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            vm.fileImportPickerUnavailable()
        }
    }

    private fun launchMergePicker(launch: () -> Unit) {
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            vm.mergePickerUnavailable()
        }
    }

    private fun applyLanguage(code: String) {
        val choice = LanguageChoice.normalize(code)
        getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString(LANGUAGE_KEY, choice).apply()
        if (Build.VERSION.SDK_INT >= 33) {
            val locales = if (choice == LanguageChoice.SYSTEM) LocaleList.getEmptyLocaleList()
            else LocaleList.forLanguageTags(choice)
            getSystemService(LocaleManager::class.java)?.applicationLocales = locales
        } else {
            // attachBaseContext applies the stored choice on the next instance.
            if (choice != LanguageChoice.SYSTEM) {
                Locale.setDefault(Locale.forLanguageTag(choice))
            } else {
                // resources.configuration still carries the previous attachBaseContext override;
                // the system resources reflect the device locale that "System" means here.
                Locale.setDefault(Resources.getSystem().configuration.locales[0])
            }
            recreate()
        }
    }

    /** FLAG_SECURE hides the app from screenshots and the recents thumbnail. */
    private fun setSecure(secure: Boolean) {
        if (secure) window.setFlags(WindowManager.LayoutParams.FLAG_SECURE, WindowManager.LayoutParams.FLAG_SECURE)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
    }

    override fun onStart() {
        super.onStart()
        // Beim Start und bei jeder Rückkehr: die Systemsprache kann sich geändert haben oder
        // ein Gültigkeitszeitraum abgelaufen sein; materialisierte Texte neu auflösen.
        vm.refreshAnnouncements()
        // Rückkehr aus dem Hintergrund: nach der Frist sperrt das ViewModel die Oberfläche,
        // innerhalb der Frist bleibt sie offen (kurzer Wechsel in die Bank-App und zurück).
        vm.appCameToForeground(SystemClock.elapsedRealtime())
    }

    override fun onStop() {
        super.onStop()
        // #1428 (2.5): leaving the foreground only records the time; the vault stays open and the
        // snapshot stays loaded, so coming back costs one prompt instead of a full re-read.
        // Gesperrt wird erst, wenn die Rückkehr nach der Frist kommt (appCameToForeground).
        if (!isChangingConfigurations) vm.appWentToBackground(SystemClock.elapsedRealtime())
    }

    private companion object {
        const val PREFS = "girocrab_preferences"
        const val LANGUAGE_KEY = "language"

        fun storedLanguage(context: Context): String {
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            if (prefs.contains(LANGUAGE_KEY)) {
                return LanguageChoice.normalize(prefs.getString(LANGUAGE_KEY, LanguageChoice.SYSTEM))
            }
            // Before the SharedPreferences key existed, API 33+ stored the choice only in the
            // framework LocaleManager; migrate it so a previous explicit language is not lost.
            val frameworkLanguage = if (Build.VERSION.SDK_INT >= 33) {
                val locales = context.getSystemService(LocaleManager::class.java)?.applicationLocales
                if (locales != null && !locales.isEmpty) locales[0]?.language else null
            } else null
            return LanguageChoice.normalize(frameworkLanguage)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GiroCrabRoot(
    vm: AppViewModel,
    setSecure: (Boolean) -> Unit,
    onLanguage: (String) -> Unit = {},
    onExportBackup: (String) -> Unit = {},
    onRestoreBackup: () -> Unit = {},
    onImportFile: () -> Unit = {},
    onMergeVault: () -> Unit = {},
    onExportVault: (ManagedVault) -> Unit = {},
    onExportCollectionFile: (DebitFile) -> Unit = {},
    backupBusy: Boolean = false,
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val visible by vm.visibleBookings.collectAsStateWithLifecycle()
    // Nach einem Prozessneustart ist dem ViewModel der Cache-Ordner unbekannt, bis die erste
    // Vorschau öffnet; so räumt er Reste früherer Prozesse beim Start und Sperren ab.
    val appContext = LocalContext.current.applicationContext
    LaunchedEffect(Unit) { vm.attachCacheDir(appContext.cacheDir) }
    val fileImport by vm.fileImport.collectAsStateWithLifecycle()
    val merge by vm.merge.collectAsStateWithLifecycle()
    val vaultManagement by vm.vaults.collectAsStateWithLifecycle()
    val offlineAccountCreation by vm.offlineAccountCreation.collectAsStateWithLifecycle()
    var detail by remember { mutableStateOf<Booking?>(null) }
    // Die gewählte Buchung kann sich durch einen Kern-Write (Domain, Kategorie …) ändern: lies
    // den aktuellen Stand aus dem Snapshot, statt am alten Objekt zu kleben.
    val openBooking = detail?.let { selected ->
        state.data.bookings.firstOrNull { it.id == selected.id } ?: selected
    }
    // 4.8a/b: Händler-Historie und Logo der offenen Buchung kommen aus dem Kern; beim Schließen
    // beide leeren. `analyticsEpoch` und `merchantSettingsRevision` steigen nach Schreibzugriffen,
    // damit eine geänderte Domain sofort neu gelesen und geladen wird.
    LaunchedEffect(
        openBooking?.id,
        openBooking?.merchantKey,
        openBooking?.merchantDomain,
        state.vaultState,
        state.analyticsEpoch,
        state.merchantSettingsRevision,
    ) {
        val booking = openBooking
        if (booking == null) {
            vm.clearMerchantHistory()
            vm.clearMerchantLogo()
        } else {
            vm.loadMerchantHistory(booking)
            vm.loadMerchantLogo(booking.merchantDomain)
        }
    }
    // 4.5: die Serienliste steht nicht im Snapshot. Sie muss auch beim Öffnen der Buchungsdetails
    // da sein, damit die Karte den Ist-Turnus zeigt und nicht „nicht erkannt".
    LaunchedEffect(detail?.id, state.vaultState, state.recurringEpoch) {
        if (detail != null && state.vaultState == VaultState.Own) vm.loadRecurring()
    }
    var showSyncLog by remember { mutableStateOf(false) }
    var editingAccount by remember { mutableStateOf<Account?>(null) }
    var showGroups by remember { mutableStateOf(false) }
    // 4.5b: der offene Editor für eine manuelle Buchung (neu oder bearbeiten); null = zu.
    var manualBooking by remember { mutableStateOf<ManualBookingRequest?>(null) }
    var showNewOfflineAccount by rememberSaveable { mutableStateOf(false) }
    // The sheet's draft is kept in the holder while the lock hides it. Closing it on purpose
    // (cancel or create) must drop that draft; only the temporary lock keeps it.
    var discardOfflineAccountDraft by remember { mutableStateOf(false) }
    // Saveable vault identity of the draft in the holder. Unlike the unsaved vaultSession, it is
    // the same for the same vault after process death and different for a replacement vault:
    // rotation and same-vault restore keep the visible draft, a different vault cannot read it.
    var offlineDraftVaultKey by rememberSaveable { mutableStateOf<String?>(null) }
    // Saved with the draft: the fingerprint of an accepted submission whose result may have been
    // committed by a previous process that died before the completion observer could run, plus
    // the offline account ids present when the submission started so an older identical account
    // cannot be mistaken for this creation.
    var pendingOfflineSubmission by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingOfflineBaselineIds by rememberSaveable(
        stateSaver = listSaver(save = { it.toList() }, restore = { it.toSet() }),
    ) { mutableStateOf(emptySet<Long>()) }
    // Live-submission ownership lives in the ViewModel so Activity recreation cannot lose it,
    // while process death resets it and lets the restored marker be reconciled against the vault.
    val offlineAccountSubmitting by vm.offlineAccountSubmitting.collectAsStateWithLifecycle()
    // True when a restored submission cannot be confirmed in the loaded vault snapshot: block
    // editing and "Anlegen" until the user dismisses the sheet.
    var offlineSubmissionUncertain by remember { mutableStateOf(false) }
    // Saveable: a process kill in the background must not lose which dialog was open — the
    // user returns from a password safe into the same flow (#2886 report). The dialog CONTENT
    // state (steps, query) is kept by the holder below, not by the process.
    var dialog by rememberSaveable { mutableStateOf<ManagementDialog?>(null) }
    val dialogStateHolder = rememberSaveableStateHolder()
    val scaffoldStateHolder = rememberSaveableStateHolder()
    // Ziel-Ebene (Tab) statt Widget-Ebene: der SaveableStateHolder bewahrt den Zustand eines
    // Tab-Inhalts über den Reiterwechsel hinaus, auch wenn der Inhalt aus der Composition fliegt.
    val tabStateHolder = rememberSaveableStateHolder()
    val accountEditStateHolder = rememberSaveableStateHolder()
    val manualBookingStateHolder = rememberSaveableStateHolder()
    val offlineAccountStateHolder = rememberSaveableStateHolder()
    val fileImportStateHolder = rememberSaveableStateHolder()
    // Session-Zähler und -Schlüssel überleben die Activity-Neuerstellung: sonst könnte nach
    // Recreation dieselbe Nummer vergeben und der alte Entwurf aus dem SaveableStateHolder
    // wiederhergestellt werden (#3670 review).
    var manualBookingSession by rememberSaveable { mutableStateOf(0) }
    var manualBookingKey by rememberSaveable { mutableStateOf(manualBookingSessionKey(0)) }
    val openManualBooking: (ManualBookingRequest) -> Unit = { request ->
        manualBookingSession = nextManualBookingSession(manualBookingSession)
        manualBookingKey = manualBookingSessionKey(manualBookingSession)
        manualBooking = request
    }
    val closeManualBooking: () -> Unit = {
        manualBookingStateHolder.removeState(manualBookingKey)
        manualBooking = null
    }
    var tab by rememberSaveable { mutableStateOf(MainTab.Bookings) }
    // Saveable identity of the vault whose tab states currently live in [tabStateHolder]: after
    // a process death it is restored, so a replacement vault's stale entries can be dropped.
    var tabHolderVaultKey by rememberSaveable { mutableStateOf<String?>(null) }
    var tabHistory by rememberSaveable(
        stateSaver = listSaver(
            save = { list -> list.map { it.name } },
            restore = { names -> names.mapNotNull { runCatching { MainTab.valueOf(it) }.getOrNull() } },
        ),
    ) { mutableStateOf(emptyList<MainTab>()) }
    // Der gemerkte Buchungs-Scope muss die Activity-Neuerstellung überstehen, sonst wäre nach
    // der Rückkehr aus dem Vermögen der vorher gewählte Scope weg (CodeRabbit review).
    val bookingScopeSaver = androidx.compose.runtime.saveable.Saver<Scope?, String>(
        save = { scope -> when (scope) {
            null -> ""
            Scope.All -> "all"
            is Scope.Group -> "group:${scope.groupId}"
            is Scope.OneAccount -> "account:${scope.accountId}"
        } },
        restore = { saved -> when {
            saved == "all" -> Scope.All
            saved.startsWith("group:") -> Scope.Group(saved.removePrefix("group:"))
            saved.startsWith("account:") -> Scope.OneAccount(saved.removePrefix("account:"))
            else -> null
        } },
    )
    var bookingScopeBeforePortfolio by rememberSaveable(stateSaver = bookingScopeSaver) {
        mutableStateOf<Scope?>(null)
    }
    // Der gemerkte Scope gehört zu genau diesem Tresor; nach einem Tresorwechsel darf er nicht
    // als Konto-ID im neuen Tresor landen (CodeRabbit review).
    var bookingScopeVaultKey by rememberSaveable { mutableStateOf<String?>(null) }
    val restoreBookingScope: () -> Unit = {
        val savedScope = bookingScopeBeforePortfolio
        val savedVaultKey = bookingScopeVaultKey
        if (savedScope != null && savedVaultKey == state.currentVaultKey) {
            when (savedScope) {
                Scope.All -> vm.selectAll()
                is Scope.Group -> vm.selectGroup(savedScope.groupId)
                is Scope.OneAccount -> vm.selectAccount(savedScope.accountId)
            }
        }
        bookingScopeBeforePortfolio = null
        bookingScopeVaultKey = null
    }
    val enterPortfolio: () -> Unit = {
        if (tab != MainTab.Portfolio) {
            bookingScopeBeforePortfolio = state.scope
            bookingScopeVaultKey = state.currentVaultKey
            vm.selectAll()
        }
    }
    val navigateTo: (MainTab) -> Unit = { next ->
        if (next != tab) {
            if (next == MainTab.Portfolio) enterPortfolio()
            else if (tab == MainTab.Portfolio) restoreBookingScope()
            tabHistory = TabBackStack.push(tabHistory, from = tab, to = next)
            tab = next
        }
    }
    val popTab: () -> Boolean = {
        val popped = TabBackStack.pop(tabHistory, tab)
        if (popped != null) {
            val next = popped.first
            if (next == MainTab.Portfolio) enterPortfolio()
            else if (tab == MainTab.Portfolio) restoreBookingScope()
            tab = next
            tabHistory = popped.second
            true
        } else {
            false
        }
    }
    // Aktiver Tab im „Mehr"-Screen; hier gehalten, damit ein Wechsel des Haupt-Tabs ihn bewahrt.
    var settingsTab by rememberSaveable { mutableStateOf(0) }
    var lockPreview by rememberSaveable { mutableStateOf(false) }

    val locked =
        (state.vaultState == VaultState.Locked && !state.loading) || state.backgroundLocked || lockPreview
    BackHandler(enabled = lockPreview) { lockPreview = false }
    BackHandler(enabled = !locked && TabBackStack.pop(tabHistory, tab) != null) {
        popTab()
    }
    // The content stays composed under the lock overlay now, so FLAG_SECURE has to cover the
    // locked window as well — otherwise the recents thumbnail shows real bookings.
    LaunchedEffect(state.privacyMode, locked) { setSecure(state.privacyMode || locked) }
    // Die wiederkehrenden Zahlungen kommen aus dem Kern; erst beim Öffnen des Zahlungs-Tabs lesen.
    LaunchedEffect(tab, state.vaultState, state.recurringEpoch) {
        if (tab == MainTab.Payments && state.vaultState == VaultState.Own) vm.loadRecurring()
    }
    // 4.1a: Das Ungelesen-Abzeichen am Einstieg „Mehr“ kommt aus dem Kern, nur im eigenen Tresor.
    // `analyticsEpoch` steigt auch nach einem Bank-Schreibzugriff, der neue ungelesene PDFs
    // ablegen kann, ohne den Tresorzustand zu ändern (#3670 review).
    LaunchedEffect(state.vaultState, state.analyticsEpoch) {
        if (state.vaultState == VaultState.Own) vm.loadDocumentBadge()
    }
    // A vault adoption must not inherit another vault's sheet visibility or draft. On process death
    // the ViewModel starts at session 0 with no vault key, so the restored holder stays untouched
    // until unlock: the same vault keeps its draft, a replacement vault drops the old key.
    LaunchedEffect(state.vaultSession, state.currentVaultKey) {
        val dropped = OfflineAccountDraftScope.keysToDropOnAdoption(
            state.vaultSession, state.currentVaultKey, offlineDraftVaultKey,
        )
        if (dropped.isNotEmpty()) {
            dropped.forEach(offlineAccountStateHolder::removeState)
            showNewOfflineAccount = false
            discardOfflineAccountDraft = false
            pendingOfflineSubmission = null
            pendingOfflineBaselineIds = emptySet()
            offlineSubmissionUncertain = false
            vm.cancelOfflineAccountCreation()
        }
        if (state.vaultSession > 0) offlineDraftVaultKey = state.currentVaultKey
    }
    // Tresor-Wechsel/Ersatz darf den Tab-Zustand des früheren Tresors nicht zeigen: die
    // SaveableStateHolder-Einträge der alten Tresor-Identität werden gelöscht. Nach einem
    // Prozess-Tod enthält der wiederhergestellte Holder ebenfalls den alten Stand; der
    // saveable `tabHolderVaultKey` deckt genau diesen Fall ab. Der Effekt läuft nach dem
    // Vergessen des alten Providers (der dort gespeichert hat), die Löschung überschreibt
    // die Ablage also nicht.
    LaunchedEffect(state.currentVaultKey) {
        val key = state.currentVaultKey
        val previous = tabHolderVaultKey
        if (previous != null && previous != key) {
            MainTab.entries.forEach { t -> tabStateHolder.removeState(bookingsTabStateKey(previous, t)) }
        }
        tabHolderVaultKey = key
    }
    // Creation completion lives in the ViewModel: after Activity recreation the current
    // composition observes it and closes its restored sheet / drops its saved draft.
    LaunchedEffect(offlineAccountCreation?.token) {
        val creation = offlineAccountCreation ?: return@LaunchedEffect
        if (creation.success && showNewOfflineAccount) {
            showNewOfflineAccount = false
            discardOfflineAccountDraft = true
        }
        pendingOfflineSubmission = null
        pendingOfflineBaselineIds = emptySet()
        offlineSubmissionUncertain = false
        vm.consumeOfflineAccountCreation(creation.token)
    }
    // A process death between the core commit and the completion callback leaves a pending
    // marker with the restored sheet. Reconcile it against the loaded vault only when no live
    // ViewModel operation owns the marker: if an account created by this submission is already
    // there, close the sheet and drop the draft; otherwise block a second "Anlegen".
    LaunchedEffect(
        pendingOfflineSubmission, pendingOfflineBaselineIds, offlineAccountSubmitting,
        showNewOfflineAccount,
        state.loading, state.vaultState, state.currentVaultKey, state.data.accounts,
    ) {
        val marker = pendingOfflineSubmission
        if (marker == null || offlineAccountSubmitting || !showNewOfflineAccount ||
            state.loading || state.vaultState != VaultState.Own || state.currentVaultKey == null
        ) return@LaunchedEffect
        val baseline = pendingOfflineBaselineIds
        val candidates = state.data.accounts.filter { it.connectionId == null }.mapNotNull { acc ->
            acc.id.toLongOrNull()?.let { id ->
                OfflineAccountDraftScope.PendingAccount(
                    id = id,
                    name = acc.name,
                    coreKind = OfflineAccountKindOption.entries
                        .firstOrNull { it.appKind == acc.kind }?.coreKind.orEmpty(),
                    currency = acc.currency,
                    balanceCents = acc.balanceCents,
                )
            }
        }
        if (OfflineAccountDraftScope.committedSubmissionExists(candidates, marker, baseline)) {
            pendingOfflineSubmission = null
            pendingOfflineBaselineIds = emptySet()
            offlineSubmissionUncertain = false
            showNewOfflineAccount = false
            discardOfflineAccountDraft = true
        } else {
            offlineSubmissionUncertain = true
        }
    }
    // Runs after the provider has left the composition and saved its state, so the removal
    // cannot be overwritten by that disposal.
    SideEffect {
        if (discardOfflineAccountDraft) {
            offlineAccountStateHolder.removeState(OfflineAccountDraftScope.key(state.currentVaultKey))
            discardOfflineAccountDraft = false
        }
    }

    // The unlocker owns the Keystore cipher: without an authenticated prompt nothing is unwrapped.
    val context = LocalContext.current
    val unlocker = remember(context) {
        (context as? FragmentActivity)?.let { activity ->
            VaultUnlocker(
                keyStore = VaultKeyStore(VaultKeyStore.defaultFile(activity.filesDir)),
                opener = NativeVaultOpener(),
                prompt = AndroidCipherPrompt(activity),
                filesDir = activity.filesDir,
            )
        }
    }
    var unlockMessage by remember { mutableStateOf<String?>(null) }
    // Only offered after a vault really opened: a labelled way out, not a silent demo fallback.
    var demoEscape by remember { mutableStateOf(false) }
    // Tresor anlegen (#1428): angeboten, sobald der Entsperren-Versuch „nichts eingerichtet“
    // meldete. Vorher nicht — auf einem Gerät mit Tresor ist der Punkt nur Verwirrung.
    var offerSetup by rememberSaveable { mutableStateOf(false) }
    // „Konto anlegen“ im Demo auf einem frischen Gerät: kein Entsperren ohne Tresor, sondern
    // direkt der Anlege-Weg mit Hinweis und Rückweg in die Demo (iOS: allowCreate beim ersten Unlock).
    // Beide Flags überleben Activity-Rekreation wie der pending Key im ViewModel (#1472).
    var setupMode by rememberSaveable { mutableStateOf(false) }
    var keyRestoreAvailable by remember { mutableStateOf(false) }
    var showRestoreKey by remember { mutableStateOf(false) }
    // Only the enrollment is missing: the lock screen offers the way to the system settings.
    var offerEnrollment by remember { mutableStateOf(false) }
    // Der pending key liegt im ViewModel (#1472): Activity-Rekreation darf den Dialog nicht
    // verlieren, aber ein Bundle darf den Schlüssel nie enthalten.

    // Import path from #1428 (2.6): Android never creates a vault, so this is the only way in.
    val importer = remember(context) {
        (context as? FragmentActivity)?.let { activity ->
            VaultImporter(
                keyStore = VaultKeyStore(VaultKeyStore.defaultFile(activity.filesDir)),
                opener = NativeVaultOpener(),
                prompt = AndroidCipherPrompt(activity),
                filesDir = activity.filesDir,
                // Executed before storeWrapped: no window in which a committed replacement vault
                // still shares the previous vault's draft identity after a process death.
                onBeforeCommit = { OfflineAccountVaultIdentity.rotateOnReplacement(context.applicationContext) },
            )
        }
    }
    var pendingBackup by remember { mutableStateOf<File?>(null) }
    // Counts selections: a slow copy must not replace the backup the user picked afterwards.
    val backupGeneration = remember { java.util.concurrent.atomic.AtomicInteger(0) }
    val scope = rememberCoroutineScope()
    val pickBackup = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val mine = backupGeneration.incrementAndGet()
        // A slow provider must not block the lock screen: copy off the main thread, publish on it.
        scope.launch {
            // One file per selection: a second choice must not truncate the file the dialog reads.
            // A cache that cannot be written (full, permission gone) must not end the coroutine
            // with an uncaught IOException — the lock screen has to say something instead.
            val target = runCatching { File.createTempFile("import-", ".gcbackup", context.cacheDir) }
                .getOrElse {
                    unlockMessage = "Im Zwischenspeicher ließ sich keine Datei anlegen."
                    return@launch
                }
            // Whatever ends this copy — success, a read error, or a cancellation on rotation —
            // the staging file is dropped unless it was handed to the password dialog.
            var published = false
            try {
                val copied = withContext(Dispatchers.IO) {
                    runCatching {
                        context.contentResolver.openInputStream(uri)?.use { input ->
                            target.outputStream().use { output -> input.copyTo(output) }
                        } ?: error("no stream")
                    }.isSuccess
                }
                // Another selection was made while this one copied: its result wins, this one goes.
                if (mine != backupGeneration.get()) return@launch
                if (copied) {
                    pendingBackup?.delete()
                    pendingBackup = target
                    published = true
                } else {
                    unlockMessage = "Die gewählte Datei ließ sich nicht lesen."
                }
            } finally {
                if (!published) target.delete()
            }
        }
    }

    // 4.1b: SAF-Import für Dokumente. Die gewählte Datei wird wie beim Backup in `cacheDir`
    // zwischengespeichert; das ViewModel liest die Bytes im IO-Thread und legt sie im Kern ab.
    val documentImportGeneration = remember { java.util.concurrent.atomic.AtomicInteger(0) }
    val pickDocument = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        val mine = documentImportGeneration.incrementAndGet()
        scope.launch {
            val target = runCatching { File.createTempFile("beleg-", ".import", context.cacheDir) }
                .getOrElse {
                    vm.setNotice("Im Zwischenspeicher ließ sich keine Datei anlegen.")
                    return@launch
                }
            var handedOff = false
            try {
                val name = withContext(Dispatchers.IO) { documentName(context, uri) }
                val copied = withContext(Dispatchers.IO) {
                    runCatching {
                        context.contentResolver.openInputStream(uri)?.use { input ->
                            target.outputStream().use { output ->
                                val buffer = ByteArray(16 * 1024)
                                var total = 0L
                                while (true) {
                                    // `runCatching` fängt CancellationException ab: ohne expliziten
                                    // Abbruch läse eine Rotation die Datei bis zum Limit weiter,
                                    // und das `finally` könnte die Zwischendatei nicht löschen.
                                    if (!isActive) throw CancellationException()
                                    val count = input.read(buffer)
                                    if (!isActive) throw CancellationException()
                                    if (count < 0) break
                                    total += count
                                    if (total > MAX_FILE_IMPORT_BYTES) {
                                        throw IllegalArgumentException("Die Datei ist zu groß (maximal 25 MB).")
                                    }
                                    output.write(buffer, 0, count)
                                }
                            }
                        } ?: error("no stream")
                    }.onFailure { if (it is CancellationException) throw it }
                }
                // Another selection was made while this one copied: its result wins, this one goes.
                if (mine != documentImportGeneration.get()) return@launch
                if (copied.isSuccess) {
                    handedOff = true
                    vm.importDocument(name, target.path)
                } else if (copied.exceptionOrNull() is IllegalArgumentException) {
                    vm.setNotice("Die Datei ist zu groß (maximal 25 MB).")
                } else {
                    vm.setNotice("Die gewählte Datei ließ sich nicht lesen.")
                }
            } finally {
                if (!handedOff) target.delete()
            }
        }
    }

    var documentExportRequest by remember { mutableStateOf<Pair<List<Long>, String>?>(null) }
    val pickDocumentFolder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        val request = documentExportRequest
        documentExportRequest = null
        if (uri == null || request == null) return@rememberLauncherForActivityResult
        runCatching {
            context.contentResolver.takePersistableUriPermission(
                uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
            )
        }
        vm.exportDocuments(context, uri, request.first, request.second)
    }

    if (state.loading && state.vaultState == VaultState.Locked) {
        Box(Modifier.fillMaxSize())
        return
    }

    // Everything below stays composed while the background lock is active: a short visit to
    // a password safe must not throw away an in-progress flow (#2886). The lock screen is an
    // in-app overlay on top; AlertDialog windows cannot sit underneath one, so they are gated
    // off while locked — the holder keeps their content state and restores it on unlock.
    Box(Modifier.fillMaxSize()) {

    // A rejected write has to be visible: `state.error` was set all along but never shown, so an
    // edit the vault did not take looked like it worked (#1430).
    val snackbarHostState = remember { SnackbarHostState() }
    // #1430 rule: a rejected write has to be VISIBLE. While locked the snackbar would run
    // 4 s unseen and clear the error, so only show and clear it when unlocked; the message
    // then appears right after the unlock. While the account editor is open, its own error
    // text stays visible inside the sheet instead of disappearing behind the modal (#3670 review).
    // Likewise the offline account sheet shows creation errors in-sheet instead of a snackbar.
    LaunchedEffect(state.error, locked, editingAccount, showNewOfflineAccount) {
        if (locked || editingAccount != null || showNewOfflineAccount) return@LaunchedEffect
        val message = state.error ?: return@LaunchedEffect
        // Fehler bleiben stehen, bis man sie schließt: ein Abruf, der beim PIN-Eintrag scheitert,
        // verschwand sonst nach Sekunden — der Nutzer sah „keine Fehlermeldung" (#2848).
        snackbarHostState.showSnackbar(message, withDismissAction = true, duration = SnackbarDuration.Indefinite)
        vm.clearError()
    }
    LaunchedEffect(state.notice, state.noticeDomain, state.privacyMode, locked) {
        if (locked) return@LaunchedEffect
        val notice = state.notice ?: return@LaunchedEffect
        // Der Datenschutzmodus kann sich noch ändern, während der Hinweis queued oder sichtbar
        // ist: deshalb erst beim Anzeigen verdecken, nicht nur beim Speichern (CodeRabbit #3741).
        val domain = state.noticeDomain
        val message = if (state.privacyMode && !domain.isNullOrEmpty()) {
            notice.replace(domain, "••••••")
        } else {
            notice
        }
        snackbarHostState.showSnackbar(message, withDismissAction = true)
        vm.clearNotice()
    }
    // 4.5a: „Alle als gelesen“ ist über denselben Snackbar-Host zurücknehmbar wie Fehler und
    // Meldungen — kein zweiter Host in der Buchungsliste, der über dem Sperrbildschirm liegt.
    LaunchedEffect(state.undoCheckedIds, locked) {
        if (locked) return@LaunchedEffect
        val ids = state.undoCheckedIds
        if (ids.isEmpty()) return@LaunchedEffect
        val result = snackbarHostState.showSnackbar(
            message = if (ids.size == 1) "1 Buchung als geprüft markiert" else "${ids.size} Buchungen als geprüft markiert",
            actionLabel = "Rückgängig",
            withDismissAction = true,
        )
        if (result == SnackbarResult.ActionPerformed) vm.undoMarkAllChecked() else vm.clearUndoChecked()
    }

    // Bei aktiver Mehrfachauswahl führt Zurück zum Verlassen der Auswahl statt aus der App.
    BackHandler(enabled = state.selectedBookingIds.isNotEmpty()) { vm.clearSelection() }
    // Jeder erfolgreiche Tresor-Zugang (Setup, Import, Key-Restore, Entsperren) räumt den
    // Einrichtungszustand — sonst zeigt ein späterer Lock-Screen fälschlich „Eigenes Konto anlegen“.
    LaunchedEffect(locked) {
        if (!locked) {
            setupMode = false
            offerSetup = false
        }
    }
    // „Konto anlegen“-Setup nur auf einem tatsächlich frischen Gerät (auch nach Prozess-Tod mit
    // rememberSaveable); einmal pro Eintritt in den Lock-Screen prüfen, nicht je Recomposition.
    val freshDevice = remember(locked, setupMode, offerSetup, context) { isFreshVaultDevice(context) }
    // Aus dem „Konto anlegen“-Einstieg führt auch die System-Zurück-Taste in die Demo zurück.
    BackHandler(enabled = locked && setupMode && freshDevice && !lockPreview && !state.backgroundLocked) {
        setupMode = false
        offerSetup = false
        unlockMessage = null
        vm.showDemo()
    }

    // While locked the lock overlay must not end up below a window-based dialog: the whole
    // scaffold leaves the composition and the saved state restores it on unlock.
    if (!locked) {
        scaffoldStateHolder.SaveableStateProvider("scaffold") {
    var navMenuOpen by remember { mutableStateOf(false) }
    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        if (tab == MainTab.More) "Einstellungen" else tab.label,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                actions = {
                    Box {
                        TextButton(onClick = { navMenuOpen = true }) { Text("Mehr") }
                        DropdownMenu(expanded = navMenuOpen, onDismissRequest = { navMenuOpen = false }) {
                            DropdownMenuItem(
                                text = { Text("Konten") },
                                onClick = { navMenuOpen = false; navigateTo(MainTab.Accounts) },
                            )
                            DropdownMenuItem(
                                text = { Text("Analysen") },
                                onClick = { navMenuOpen = false; navigateTo(MainTab.Analytics) },
                            )
                            DropdownMenuItem(
                                text = { Text("Einstellungen") },
                                onClick = { navMenuOpen = false; navigateTo(MainTab.More) },
                            )
                        }
                    }
                },
            )
        },
        bottomBar = {
            NavigationBar(
                containerColor = MaterialTheme.colorScheme.surface,
                tonalElevation = 0.dp,
            ) {
                MainBottomTabs.forEach { t ->
                    NavigationBarItem(
                        selected = tab == t,
                        onClick = { navigateTo(t) },
                        icon = {
                            if (t == MainTab.Documents && state.unseenDocuments > 0) {
                                BadgedBox(
                                    badge = { Badge { Text(state.unseenDocuments.toString()) } },
                                ) { Icon(t.icon, contentDescription = t.label) }
                            } else {
                                Icon(t.icon, contentDescription = t.label)
                            }
                        },
                        label = {
                            Text(
                                t.label,
                                style = MaterialTheme.typography.labelMedium,
                                maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis,
                            )
                        },
                    )
                }
            }
        },
    ) { inner ->
        Column(Modifier.padding(inner).fillMaxSize()) {
            // True while a write and the reload behind it run; indeterminate because there is no
            // honest share to show — the core does not report progress.
            if (state.saving) {
                LinearProgressIndicator(Modifier.fillMaxWidth().height(2.dp))
            }
            if (state.demoActive) {
                DemoBanner(
                    vaultMayHoldRealData = state.vaultMayHoldRealData,
                    onCreateOwnAccount = {
                        // On a fresh device there is nothing to unlock: go straight to the setup
                        // screen with an explanation and a way back to the demo, instead of a
                        // generic lock screen whose "Entsperren" button has no function.
                        setupMode = isFreshVaultDevice(context)
                        offerSetup = setupMode
                        unlockMessage = null
                        demoEscape = false
                        vm.showOwnVault()
                    },
                    onBackToOwnVault = vm::showOwnVault,
                    onTestLockScreen = { lockPreview = true },
                )
            }
            Box(Modifier.weight(1f).fillMaxSize()) {
                val ownEmpty = state.vaultState == VaultState.Own && state.data.accounts.isEmpty()
                when {
                    ownEmpty && tab == MainTab.Bookings -> EmptyVaultCard(
                        // iOS EmptyVaultCard: „Bank suchen und hinzufügen“ öffnet den Anlege-Dialog
                        // direkt (AddBankSheet), nicht erst die leere Kontoübersicht.
                        onAddBank = { dialog = ManagementDialog.AddBank },
                        onRestore = {
                            navigateTo(MainTab.More)
                            settingsTab = 4
                        },
                        modifier = Modifier.align(Alignment.TopCenter),
                    )
                    else -> when (tab) {
                        // Ziel-Ebene: der Provider bewahrt die rememberSaveable-Filter der
                        // Umsätze über den Reiterwechsel, ohne sie in den ViewModel zu heben.
                        MainTab.Bookings -> tabStateHolder.SaveableStateProvider(
                            bookingsTabStateKey(state.currentVaultKey, MainTab.Bookings),
                        ) {
                          Column(Modifier.fillMaxSize()) {
                          AnnouncementsBanner(
                            announcements = state.announcements,
                            dismissedIds = state.dismissedAnnouncementIds,
                            onDismiss = vm::dismissAnnouncement,
                          )
                          BookingStreamScreen(
                            state = state,
                            bookings = visible,
                            onSearch = vm::setSearch,
                            onFilter = vm::setFilter,
                            onSearchAndFilter = vm::setSearchAndFilter,
                            onFetch = {
                                val accountId = (state.scope as? Scope.OneAccount)?.accountId
                                if (accountId != null) vm.startAccountSync(accountId) else vm.requestSyncAll()
                            },
                            onNewTransfer = { navigateTo(MainTab.Payments) },
                            onOpenBooking = { detail = it },
                            onToggleChecked = vm::toggleBookingChecked,
                            onMarkAllChecked = vm::markAllChecked,
                            selectedIds = state.selectedBookingIds,
                            onToggleSelection = vm::toggleBookingSelection,
                            onAddSelection = vm::addBookingSelection,
                            onClearSelection = vm::clearSelection,
                            onScope = { scope ->
                                when (scope) {
                                    Scope.All -> vm.selectAll()
                                    is Scope.Group -> vm.selectGroup(scope.groupId)
                                    is Scope.OneAccount -> vm.selectAccount(scope.accountId)
                                }
                            },
                            onApplySuggestion = vm::setCategory,
                            onSetCategory = vm::setCategoryForBookings,
                            onClearScope = vm::selectAll,
                            onBackToAccounts = {
                                var hist = tabHistory
                                var cur = tab
                                var dest: MainTab? = null
                                while (dest == null) {
                                    val popped = TabBackStack.pop(hist, cur) ?: break
                                    hist = popped.second
                                    cur = popped.first
                                    if (cur == MainTab.Accounts) dest = cur
                                }
                                tab = dest ?: MainTab.Accounts
                                tabHistory = hist
                            },
                            modifier = Modifier.weight(1f),
                          )
                          }
                        }
                        MainTab.Accounts -> Column(Modifier.fillMaxSize()) {
                          // Das Abruf-Ergebnis steht als eigene, benannte Karte oben — nicht
                          // beziehungslos unter der Kontenliste. Im Privatsphäre-Modus bleibt es
                          // ausgeblendet, wie in den Einstellungen.
                          if (!state.privacyMode && (state.syncBusy || state.syncNotice != null || state.syncWarnings.isNotEmpty())) {
                            Card(
                              colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
                              modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
                            ) {
                              Column(Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                Text(
                                    if (state.syncBusy) "Abruf läuft …" else "Abruf abgeschlossen",
                                    style = MaterialTheme.typography.titleSmall,
                                )
                                state.syncNotice?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                                state.syncWarnings.forEach { warning ->
                                  Text(warning, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                                }
                                if (!state.syncBusy) {
                                  TextButton(onClick = vm::dismissSyncNotice) { Text("Fertig") }
                                }
                              }
                            }
                          }
                          AccountsAndWealthScreen(
                            modifier = Modifier.weight(1f),
                            state = state,
                            badges = AccountsBadges(
                                unreadBookings = state.data.bookings.count { !it.checked },
                                documents = state.data.bookings.sumOf { it.documentCount },
                                unreadByAccount = state.data.bookings.filter { !it.checked }.groupingBy { it.accountId }.eachCount(),
                                documentsByAccount = state.data.bookings.groupBy { it.accountId }.mapValues { (_, v) -> v.sumOf { it.documentCount } },
                            ),
                            onSelectGroup = { vm.selectGroup(it); navigateTo(MainTab.Bookings) },
                            onSelectAccount = { vm.selectAccount(it); navigateTo(MainTab.Bookings) },
                            onSync = { vm.startAccountSync(it.id) },
                            onEditAccount = { editingAccount = it },
                            onNewManualBooking = { accountId -> openManualBooking(ManualBookingRequest(accountId)) },
                            onNewOfflineAccount = {
                                offlineDraftVaultKey = state.currentVaultKey
                                showNewOfflineAccount = true
                            },
                            onOpenWealth = { navigateTo(MainTab.Portfolio) },
                            onOpenGroups = { showGroups = true },
                            onImportFile = onImportFile,
                          )
                        }
                        MainTab.Analytics -> AnalyticsScreen(state, vm, onShowBookings = { navigateTo(MainTab.Bookings) })
                        MainTab.Payments -> if (locked) {
                            // TransferRunDialogs is a sheet window and would sit above the lock;
                            // transferChallenge is ViewModel state, so the TAN step returns
                            // after the unlock (field inputs start fresh, as before this change).
                            Box(Modifier.fillMaxSize())
                        } else PaymentsScreen(
                            state = state,
                            onIgnoreRecurring = vm::ignoreRecurring,
                            onResetRecurring = vm::resetRecurring,
                            onSetRecurringInterval = vm::setRecurringInterval,
                            onSubmitTransfer = vm::startTransfer,
                            onSubmitTransferCode = vm::submitTransferCode,
                            onConfirmTransferPayee = vm::confirmTransferPayee,
                            onCancelTransfer = vm::cancelTransfer,
                            onDismissTransfer = vm::dismissTransfer,
                            onClearError = vm::clearError,
                            onLoadTransferTemplates = vm::loadTransferTemplates,
                            onSaveTransferTemplate = vm::saveTransferTemplate,
                            onDeleteTransferTemplate = vm::deleteTransferTemplate,
                            onSubmitStandingOrder = vm::startStandingOrder,
                            onSubmitBatchTransfer = { draft, pin -> vm.startBatchTransfer(draft, pin) },
                            onBatchDraftChange = vm::updateBatchDraft,
                            onCloseBatch = vm::clearBatchDraft,
                            onOpenCollection = { vm.openCollection() },
                            onCloseCollection = vm::closeCollection,
                            onSelectCollectionAccount = vm::selectCollectionAccount,
                            onSaveCreditorId = vm::saveCreditorId,
                            onEditCollectionLines = vm::updateCollectionLines,
                            onChangeCollectionDue = vm::updateCollectionDraftDue,
                            onBuildCollection = vm::buildCollectionFiles,
                            onSubmitCollection = vm::submitCollection,
                            onMarkCollected = vm::markCollectedFiles,
                            onClearCollectionFiles = vm::clearCollectionFiles,
                            onExportCollectionFile = onExportCollectionFile,
                            onAcknowledgeCollectionUnknown = vm::acknowledgeCollectionUnknown,
                            onPasteClipboard = {
                                runCatching {
                                    context.getSystemService(android.content.ClipboardManager::class.java)
                                        ?.primaryClip?.takeIf { it.itemCount > 0 }
                                        ?.getItemAt(0)?.coerceToText(context)?.toString()
                                }.getOrNull()
                            },
                        )
                        MainTab.Portfolio -> Column(Modifier.fillMaxSize()) {
                          PortfolioAndAssetsScreen(
                            state = state,
                            onUpsertLoan = vm::upsertLoan,
                            onDeleteLoan = vm::deleteLoan,
                            onUpsertAsset = vm::upsertAsset,
                            onDeleteAsset = vm::deleteAsset,
                            onScope = { id -> if (id == null) vm.selectAll() else vm.selectAccount(id) },
                            onDepotHistoryDays = vm::setDepotHistoryDays,
                            onLoadCrypto = vm::loadCryptoPositions,
                            onRefreshCrypto = vm::refreshCryptoPrices,
                            onSaveCrypto = vm::saveCryptoPosition,
                            onDeleteCrypto = vm::deleteCryptoPosition,
                            onRefreshAssetPrices = { vm.refreshAssetPrices() },
                            onOpenAssetHistory = vm::openAssetItemHistory,
                            onCloseAssetHistory = vm::closeAssetItemHistory,
                            onDepotDetailsAccount = vm::setDepotDetailsAccount,
                            onDepotSavingsMonths = vm::setDepotSavingsMonths,
                            onOpenHoldingClassification = vm::openHoldingClassification,
                            onSaveHoldingClassification = vm::saveHoldingClassification,
                            onCloseHoldingClassification = vm::closeHoldingClassification,
                          )
                        }
                        MainTab.Documents -> DocumentsScreen(
                            state = state,
                            onLoad = vm::loadDocuments,
                            onMarkSeen = vm::markDocumentsSeen,
                            onMarkAllSeen = vm::markAllDocumentsSeen,
                            onOpen = { vm.openDocument(context, it) },
                            onImport = {
                                runCatching { pickDocument.launch("*/*") }
                                    .onFailure { vm.setNotice("Keine Dateiauswahl verfügbar.") }
                            },
                            onExport = { ids, subfolder ->
                                documentExportRequest = ids to subfolder
                                runCatching { pickDocumentFolder.launch(null) }
                                    .onFailure {
                                        documentExportRequest = null
                                        vm.setNotice("Keine Ordnerauswahl verfügbar.")
                                    }
                            },
                            onLinkDocuments = vm::linkDocuments,
                            onUnlinkDocuments = vm::unlinkDocuments,
                            onSetAccount = vm::setDocumentsAccount,
                            onDeleteDocuments = vm::deleteDocuments,
                        )
                        MainTab.More -> SettingsScreen(
                            state = state,
                            settingsTab = settingsTab,
                            onSettingsTab = { settingsTab = it },
                            onLanguage = { vm.setLanguage(it); onLanguage(it) },
                            onTogglePrivacy = vm::togglePrivacy,
                            onUseOwnFintsId = vm::setOwnFintsId,
                            onFintsProductId = vm::setFintsProductId,
                            onCommitFintsProductId = vm::commitFintsProductId,
                            onExportBackup = onExportBackup,
                            onRestoreBackup = onRestoreBackup,
                            onImportFile = onImportFile,
                            onMergeVault = onMergeVault,
                            onToggleAnnouncements = vm::setAnnouncementsEnabled,
                            onDismissAnnouncement = vm::dismissAnnouncement,
                            onStartQuietSync = vm::startQuietSyncAll,
                            onOpenSyncLog = { showSyncLog = true },
                            onSaveSetting = vm::setVaultSetting,
                            onRevealSetting = { key -> vm.revealSetting(key) },
                            vaultManagement = vaultManagement,
                            onLoadVaults = { vm.loadVaults() },
                            onClearVaultCreateError = vm::clearVaultCreateError,
                            onCreateVault = { name -> vm.createVault(name) },
                            onDeleteVault = { vault -> vm.deleteVault(vault) },
                            onExportVault = onExportVault,
                            merchantEnabled = state.merchantEnabled,
                            merchantBuiltin = state.merchantBuiltin,
                            merchantCustomNames = state.merchantCustomNames,
                            merchantError = state.merchantError,
                            onLoadMerchants = vm::loadMerchantSettings,
                            onToggleMerchant = vm::setMerchantRecognitionEnabled,
                            onToggleBuiltinMerchant = { key, on -> vm.setBuiltinMerchantEnabled(key, on) },
                            backupBusy = backupBusy,
                            onOpenRules = { dialog = ManagementDialog.Rules },
                            onOpenTags = { dialog = ManagementDialog.Tags },
                            onOpenCategories = { dialog = ManagementDialog.Categories },
                            onAddBank = { dialog = ManagementDialog.AddBank },
                            onDeleteBank = vm::deleteBankConnection,
                            onSaveBankEdit = vm::updateBankConnection,
                            onSaveBankDocumentsFetch = vm::setBankDocumentsFetch,
                            onTanChoice = vm::openTanChoice,
                            onSaveTanChoice = vm::saveTanChoice,
                            onCloseTanChoice = vm::closeTanChoice,
                            onSyncSchedule = vm::openSyncSchedule,
                            onSaveSyncSchedule = vm::saveSyncSchedule,
                            onCloseSyncSchedule = vm::closeSyncSchedule,
                            onSyncBank = vm::requestSync,
                            onStartSync = vm::startSync,
                            onSyncCode = vm::submitSyncCode,
                            onSkipSyncOrder = vm::skipSyncOrder,
                            onCancelSync = vm::cancelSync,
                            onDismissSync = {
                                vm.dismissSyncPrompt()
                                vm.dismissSyncNotice()
                            },
                            onOpenPortfolio = { navigateTo(MainTab.Portfolio) },
                            onOpenDocuments = { navigateTo(MainTab.Documents) },
                        )
                    }
                }
                // Abruf-Interaktion (PIN, Code, Freigabe) auf jedem Reiter, nicht nur „Mehr":
                // ein Abruf je Konto (#2809) fragt vom Kontenreiter aus.
                SyncInteractionHost(
                    state = state,
                    onStartSync = vm::startSync,
                    onSyncCode = vm::submitSyncCode,
                    onSkipSyncOrder = vm::skipSyncOrder,
                    onCancelSync = vm::cancelSync,
                    onDismissSync = {
                        vm.dismissSyncPrompt()
                        vm.dismissSyncNotice()
                    },
                )
            }
        }
    }
        }
    }

    // ModalBottomSheet opens its own window, which would draw ABOVE the lock overlay — gate it
    // like the AlertDialogs; `detail` stays set, so the sheet returns right after the unlock.
    if (!locked) {
        openBooking?.let { current ->
            BookingDetailSheet(
                current, state, vm,
                onDismiss = { detail = null },
                onEditManualBooking = { booking ->
                    openManualBooking(ManualBookingRequest(booking.accountId, booking))
                    detail = null
                },
            )
        }
        manualBooking?.let { request ->
            manualBookingStateHolder.SaveableStateProvider(manualBookingKey) {
                key(request.booking?.id ?: request.accountId) {
                    ManualBookingSheet(
                        request = request,
                        state = state,
                        onDismiss = {
                            closeManualBooking()
                        },
                        onClearError = vm::clearError,
                        onSave = { accountId, bookingId, date, cents, counterparty, purpose, categoryId, note ->
                            vm.saveManualBooking(
                                accountId, bookingId, date, cents, counterparty, purpose, categoryId, note,
                            )
                            closeManualBooking()
                        },
                        onDelete = { id ->
                            vm.deleteManualBooking(id)
                            closeManualBooking()
                        },
                    )
                }
            }
        }
        if (showNewOfflineAccount && state.vaultState == VaultState.Own &&
            state.currentVaultKey != null && offlineDraftVaultKey == state.currentVaultKey
        ) {
            val sheetKey = OfflineAccountDraftScope.key(state.currentVaultKey)
            offlineAccountStateHolder.SaveableStateProvider(sheetKey) {
                OfflineAccountSheet(
                    masked = state.privacyMode,
                    saving = state.saving || offlineAccountSubmitting || offlineSubmissionUncertain,
                    error = if (offlineSubmissionUncertain) {
                        "Die letzte Anlage konnte nach einem Neustart nicht bestätigt werden. " +
                            "Bitte prüfen, ob das Konto bereits existiert, und das Formular schließen."
                    } else state.error,
                    onClearError = {
                        if (offlineSubmissionUncertain) {
                            vm.cancelOfflineAccountCreation()
                            pendingOfflineSubmission = null
                            pendingOfflineBaselineIds = emptySet()
                            offlineSubmissionUncertain = false
                            showNewOfflineAccount = false
                            discardOfflineAccountDraft = true
                        } else vm.clearError()
                    },
                    onCreate = { submission ->
                        val submitToken = vm.beginOfflineAccountCreation() ?: return@OfflineAccountSheet
                        pendingOfflineBaselineIds = state.offlineAccountIds +
                            state.data.accounts.filter { it.connectionId == null }
                                .mapNotNull { it.id.toLongOrNull() }
                        pendingOfflineSubmission = OfflineAccountDraftScope.PendingSubmission(
                            name = submission.name,
                            coreKind = submission.kind.coreKind,
                            currency = submission.currency,
                            openingCents = submission.openingCents,
                            note = submission.note,
                            loanOriginalCents = submission.loanOriginalCents,
                        ).marker()
                        vm.createOfflineAccount(
                            name = submission.name,
                            coreKind = submission.kind.coreKind,
                            currency = submission.currency,
                            openingCents = submission.openingCents,
                            note = submission.note,
                            loanOriginalCents = submission.loanOriginalCents,
                            onResult = { success ->
                                vm.finishOfflineAccountCreation(submitToken, success)
                            },
                        )
                    },
                    onDismiss = {
                        vm.cancelOfflineAccountCreation()
                        pendingOfflineSubmission = null
                        pendingOfflineBaselineIds = emptySet()
                        offlineSubmissionUncertain = false
                        showNewOfflineAccount = false
                        discardOfflineAccountDraft = true
                    },
                )
            }
        }
        if (showSyncLog) SyncLogSheet(state = state, vm = vm, onDismiss = { showSyncLog = false })
        MergeVaultDialogs(
            state = merge,
            privacyMode = state.privacyMode,
            onConfirm = vm::confirmMerge,
            onSubmitKey = vm::submitMergeKey,
            onCancel = vm::cancelMerge,
        )
        if (fileImport.open) {
            fileImportStateHolder.SaveableStateProvider("file-import") {
                FileImportSheet(
                    importState = fileImport,
                    accounts = state.data.accounts,
                    privacyMode = state.privacyMode,
                    onSelectTarget = vm::selectFileImportTarget,
                    onConfirmImport = { preserveCategories, preserveNotes ->
                        vm.runFileImport(preserveCategories, preserveNotes)
                    },
                    onDismiss = vm::dismissFileImport,
                )
            }
        }
        if (showGroups) {
            AccountGroupsSheet(
                state = state,
                onDismiss = { showGroups = false },
                onCreate = { name, parent -> vm.createUserGroup(name, parentUuid = parent) },
                onRename = { group, name -> vm.renameUserGroup(group, name) },
                onMerge = { from, into -> vm.mergeUserGroups(from, into) },
                onSetParent = { group, parent -> vm.setUserGroupParent(group, parent) },
                onUpdate = { group, name, symbol, total -> vm.updateUserGroup(group, name, symbol, total) },
                onColor = { group, hex -> vm.setUserGroupColor(group, hex) },
                onDelete = { group -> vm.deleteUserGroup(group) },
                onMoveAccount = { accountId, groupUuid -> vm.moveAccountToGroup(accountId, groupUuid) },
                onReorderAccounts = { groupUuid, ids -> vm.reorderAccountsInGroup(groupUuid, ids) },
                onReorderGroups = { ids -> vm.reorderUserGroups(ids) },
            )
        }
        editingAccount?.let { acc ->
            accountEditStateHolder.SaveableStateProvider("account-edit") {
                key(acc.id) {
                    AccountEditSheet(
                        account = acc,
                        privacyMode = state.privacyMode,
                        error = state.error,
                        onClearError = vm::clearError,
                        onDismiss = {
                            accountEditStateHolder.removeState("account-edit")
                            editingAccount = null
                        },
                        onSave = { draft -> vm.saveAccountAll(acc, draft) },
                        onCorrect = { cents -> vm.correctOfflineBalance(acc, cents) },
                    )
                }
            }
        }
    }

        if (!locked) {
            dialogStateHolder.SaveableStateProvider("dialog") {
    when (dialog) {
        ManagementDialog.AddBank -> AddBankDialog(
            state = state,
            onDismiss = { dialog = null },
            // Der Zugang wird im Tresor angelegt; Konten und Buchungen kommen mit dem Abruf
            // (Stufe 3, Schritt 2). Die PIN aus dem Dialog geht an den ersten Abruf und wird
            // nicht im Tresor gespeichert.
            // Die Bankleitzahl geht mit: der Kern legt den FinTS-Zugang dann als `fints:<blz>` an
            // und findet die FinTS-URL dieses Instituts (#2660 review).
            onConnect = { req ->
                when {
                    // PSD2 mit Verzeichnis-Eintrag: der Zugang braucht Land und ASPSP, sonst ist
                    // er anonym und der Abruf wüsste nicht, welche Bank gemeint ist (#2848 Review).
                    req.access == BankAccess.Psd2 && req.aspsp.isNotBlank() ->
                        vm.addEnableBankingConnection(req.aspsp, req.country, req.bank.name, req.userId)
                    else -> vm.addBankConnection(req.connector(), req.bank.name, req.userId, req.bank.blz, req.pin)
                }
            },
            onTryDemo = { vm.showDemo(); dialog = null },
        )
        ManagementDialog.Rules -> RulesListDialog(state, vm, onDismiss = { dialog = null })
        ManagementDialog.Tags -> TagManagerDialog(
            state,
            onAdd = { vm.addTag(it) },
            onDelete = vm::deleteTag,
            onRename = vm::renameTag,
            onMerge = vm::mergeTagInto,
            onColor = vm::setTagColor,
            onReorder = vm::reorderTags,
            onClearError = vm::clearError,
            onDismiss = { dialog = null },
        )
        ManagementDialog.Categories -> CategoryManagerDialog(
            state,
            onAdd = { n, p -> vm.addCategory(n, parentId = p) },
            onDelete = vm::deleteCategory,
            onRoles = vm::categoryRoleChoices,
            onSetRole = vm::setCategoryRole,
            onReorder = vm::reorderCategories,
            onDismiss = { dialog = null },
        )
        null -> Unit
    }
            }
        }
        if (locked) {
        val gatedSetupMode = setupMode && !lockPreview && !state.backgroundLocked && freshDevice
        BiometricLockScreen(
            previewMode = lockPreview,
            message = unlockMessage,
            setupMode = gatedSetupMode,
            autoPrompt = !gatedSetupMode,
            onUnlockRequest = {
                val request = unlocker
                when {
                    request == null -> unlockMessage = "Entsperren ist auf diesem Gerät nicht verfügbar."
                    // #1428 (2.5): the vault never closed, so this is one prompt and no second read.
                    state.backgroundLocked -> {
                        unlockMessage = null
                        demoEscape = false
                        request.releaseSoftLock { result ->
                            if (result is UnlockResult.SoftReleased) {
                                unlockMessage = null
                                vm.clearBackgroundLock()
                            } else {
                                unlockMessage = describe(result)
                            }
                        }
                    }
                    else -> {
                        unlockMessage = null
                        demoEscape = false
                        request.unlock { result ->
                            // Reading the data is the mapper's job (#1429, 3.1). The handle goes to
                            // the ViewModel, which keeps it for the unlocked session and closes it
                            // on lock/teardown (#1880); only a failing read closes it right here.
                            unlockMessage = if (result is UnlockResult.Opened) {
                                adoptOwnSnapshot(vm, result.vault, "Tresor geöffnet, Inhalt aber nicht lesbar")
                            } else {
                                describe(result)
                            }
                            keyRestoreAvailable = result is UnlockResult.KeyInvalidated
                            demoEscape = false
                            // Nichts eingerichtet: der Anlege-Weg erscheint, wie im Apple-Client.
                            offerSetup = result is UnlockResult.NoVaultOnDevice
                        }
                    }
                }

            },
            onBackToDemo = {
                if (lockPreview) lockPreview = false
                else {
                    setupMode = false
                    offerSetup = false
                    unlockMessage = null
                    vm.showDemo()
                }
            },
            demoEscape = demoEscape,
            onImportRequest = if (lockPreview || state.backgroundLocked) null else {{
                pickBackup.launch(arrayOf("*/*"))
            }},
            onSetupRequest = if (lockPreview || state.backgroundLocked || !offerSetup || !freshDevice) null else {{
                val request = unlocker
                if (request == null) {
                    unlockMessage = "Einrichten ist auf diesem Gerät nicht verfügbar."
                } else {
                    unlockMessage = null
                    request.setup { result ->
                        offerEnrollment = (result as? UnlockResult.BiometricsMissing)?.canEnroll == true
                        val opened = result as? UnlockResult.Opened
                        unlockMessage = if (opened != null) {
                            offerSetup = false
                            setupMode = false
                            // Erst NACH der Übernahme setzen: adoptOwnSnapshot ruft closeOwnVault,
                            // und das löscht den pending Key (#3465 review).
                            val newKey = opened.recoveryKey
                            // Neuer, leerer Tresor: die Einrichtungs-Karte wartet auf dem Umsatz-Tab
                            // (iOS EmptyVaultCard) — nicht auf einer leeren Kontoübersicht.
                            tab = MainTab.Bookings
                            val message = adoptOwnSnapshot(
                                vm, opened.vault, "Tresor angelegt, Inhalt aber nicht lesbar",
                            )
                            vm.setRecoveryKey(newKey)
                            message
                        } else {
                            describe(result)
                        }
                    }
                }
            }},
            onKeyRestoreRequest = if (lockPreview || state.backgroundLocked || !keyRestoreAvailable) null else {{
                showRestoreKey = true
            }},
            onEnrollBiometrics = if (!offerEnrollment) null else {{ openBiometricEnrollment(context) }},
        )
        pendingBackup?.let { file ->
            ImportPasswordDialog(
                fileName = file.name,
                onSubmit = { password ->
                    pendingBackup = null
                    val request = importer
                    if (request == null) {
                        unlockMessage = "Import ist auf diesem Gerät nicht verfügbar."
                    } else {
                        unlockMessage = "Sicherung wird eingespielt …"
                        request.import(file.path, password) { result ->
                            offerEnrollment = (result as? ImportResult.BiometricsMissing)?.canEnroll == true
                            try {
                                unlockMessage = if (result is ImportResult.Imported) {
                                    adoptOwnSnapshot(
                                        vm, result.vault, "Sicherung eingespielt, Inhalt aber nicht lesbar",
                                    )
                                } else {
                                    describeImport(result)
                                }
                            } catch (e: Throwable) {
                                // An adoption error must never escape the main-thread handler with
                                // an unadopted imported handle still open.
                                if (result is ImportResult.Imported) runCatching { result.vault.close() }
                                unlockMessage = "Sicherung eingespielt, Tresor konnte nicht übernommen werden " +
                                    "(${e.javaClass.simpleName}: ${e.message})."
                            } finally {
                                demoEscape = result is ImportResult.Imported
                                file.delete()
                            }
                        }
                    }
                },
                onDismiss = {
                    pendingBackup?.delete()
                    pendingBackup = null
                },
            )
        }
        // Schlüssel-Wiederherstellung gehört auf den Lock-Screen: bei lokalem Tresor startet
        // die App im Locked-Zustand, sonst sieht man nach KeyInvalidated keinen Dialog.
        if (showRestoreKey) {
            RestoreKeyDialog(
                onDismiss = { showRestoreKey = false },
                onSubmit = { text ->
                    showRestoreKey = false
                    val request = unlocker
                    if (request == null) {
                        unlockMessage = "Schlüssel-Wiederherstellung ist auf diesem Gerät nicht verfügbar."
                    } else {
                        unlockMessage = "Tresor-Schlüssel wird wiederhergestellt …"
                        request.importKey(text) { result ->
                            offerEnrollment = (result as? UnlockResult.BiometricsMissing)?.canEnroll == true
                            unlockMessage = if (result is UnlockResult.Opened) {
                                keyRestoreAvailable = false
                                adoptOwnSnapshot(vm, result.vault, "Schlüssel wiederhergestellt, Inhalt aber nicht lesbar")
                            } else {
                                describe(result)
                            }
                        }
                    }
                },
            )
        }
        }
        // Wie die anderen Dialoge: hinter dem Lockoverlay darf der Schlüssel nicht erreichbar
        // sein (CodeRabbit #3465). Der pending key bleibt erhalten und erscheint nach dem Unlock.
        if (!locked) {
            state.recoveryKey?.let { key ->
                RecoveryKeyDialog(
                    key = key,
                    onCopied = { copyRecoveryKey(context, key) },
                    onDone = { vm.setRecoveryKey(null) },
                )
            }
        }
    }
}

/** Nicht wegklickbar: der Schlüssel wird genau einmal gezeigt und muss aktiv bestätigt werden. */
@Composable
internal fun RecoveryKeyDialog(key: String, onCopied: () -> Unit, onDone: () -> Unit) {
    androidx.compose.ui.window.Dialog(
        onDismissRequest = {},
        properties = androidx.compose.ui.window.DialogProperties(
            dismissOnBackPress = false,
            dismissOnClickOutside = false,
            securePolicy = androidx.compose.ui.window.SecureFlagPolicy.SecureOn,
        ),
    ) {
        androidx.compose.material3.Card(
            colors = androidx.compose.material3.CardDefaults.cardColors(
                containerColor = MaterialTheme.colorScheme.errorContainer,
                contentColor = MaterialTheme.colorScheme.onErrorContainer,
            ),
            shape = MaterialTheme.shapes.medium,
        ) {
            Column(
                Modifier.padding(24.dp)
                    .heightIn(max = 560.dp)
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(12.dp),
            ) {
                Text("Tresor-Schlüssel jetzt sichern", style = MaterialTheme.typography.headlineSmall)
                Text(
                    "Dieser Schlüssel ist die einzige Möglichkeit, den Tresor wieder zu öffnen, " +
                        "wenn das Gerät oder die Biometrie verloren geht. Die App zeigt ihn " +
                        "nur dieses eine Mal. Speichern Sie ihn jetzt in Ihrem Passwort-Safe.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    "Nicht teilen, nicht in einem Notizfeld oder Chat ablegen. Ohne Schlüssel " +
                        "und ohne vorherige Sicherung sind die Daten dauerhaft verloren.",
                    style = MaterialTheme.typography.bodySmall,
                )
                // Der Schlüssel wird weder geloggt noch in ein Bundle geschrieben und darf nicht
                // über das System-Auswahlmenü kopiert werden: Das würde die sensible Markierung
                // und das Löschen der Zwischenablage nach 60 s umgehen.
                androidx.compose.material3.Surface(
                    modifier = Modifier.fillMaxWidth(),
                    shape = MaterialTheme.shapes.small,
                    color = MaterialTheme.colorScheme.surface,
                ) {
                    Text(
                        recoveryKeyDisplayText(key),
                        fontFamily = androidx.compose.ui.text.font.FontFamily.Monospace,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.padding(12.dp),
                    )
                }
                androidx.compose.foundation.layout.Column(
                    modifier = Modifier.fillMaxWidth(),
                    verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(8.dp),
                ) {
                    androidx.compose.material3.Button(
                        onClick = onCopied,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Schlüssel kopieren")
                    }
                    androidx.compose.material3.TextButton(
                        onClick = onDone,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Ich habe ihn sicher gespeichert")
                    }
                }
            }
        }
    }
}

/** Angezeigter Text des einmalig gezeigten Tresor-Schlüssels: unverändert und vollständig. */
internal fun recoveryKeyDisplayText(key: String): String = key

/** Kopiert den Schlüssel und löscht die Zwischenablage nach 60 s, falls sie unverändert blieb. */
private fun copyRecoveryKey(context: android.content.Context, key: String) {
    val manager = context.getSystemService(android.content.ClipboardManager::class.java)
    val clip = android.content.ClipData.newPlainText("GiroCrab Tresor-Schlüssel", key)
    // Ohne diesen Extra zeigt Android 13+ den Schlüssel in der Clipboard-Vorschau (#3465).
    if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.TIRAMISU) {
        clip.description.setExtras(android.os.PersistableBundle().apply {
            putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true)
        })
    }
    manager.setPrimaryClip(clip)
    // Kein Listener: unter Android 10 wird er ohne Eingabefokus nicht informiert, und ein
    // Klassifizierungs-Update sieht wie eine Änderung aus (#3465 review). Stattdessen beim
    // Timer den aktuellen Text lesen: nur wenn es noch unser Schlüssel ist, löschen. Ein
    // Lese-Fehler (App im Hintergrund) bedeutet „nicht löschen“ — fremde Clips bleiben erhalten.
    android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
        val current = runCatching { manager.primaryClip?.getItemAt(0)?.text?.toString() }.getOrNull()
        if (current == key && android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.P) {
            manager.clearPrimaryClip()
        }
    }, 60_000L)
}

enum class ManagementDialog { AddBank, Rules, Tags, Categories }

/** Rule list with edit/delete/add; opens [RuleEditorDialog]. */
@Composable
private fun RulesListDialog(state: de.girocrab.app.model.AppUiState, vm: AppViewModel, onDismiss: () -> Unit) {
    var editing by remember { mutableStateOf<de.girocrab.app.model.Rule?>(null) }
    var creating by remember { mutableStateOf(false) }
    if (creating || editing != null) {
        RuleEditorDialog(
            state = state,
            initial = editing,
            onDismiss = { creating = false; editing = null; vm.clearRulePreview() },
            // Saving and applying are core calls; the reload behind them is what the list shows.
            onSave = { vm.saveRule(it) },
            onApplyUncategorized = { vm.applyRuleToUncategorized(it) },
            onPreview = { vm.previewRule(it) },
        )
        return
    }
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Regeln") },
        text = {
            androidx.compose.foundation.lazy.LazyColumn {
                items(state.data.rules, key = { it.id }) { r ->
                    androidx.compose.material3.ListItem(
                        modifier = Modifier.clickable { vm.clearRulePreview(); editing = r },
                        headlineContent = { Text(r.name) },
                        supportingContent = {
                            Text("${r.field.name} ${r.matchKind.name} „${r.pattern}“ · ${vm.category(r.categoryId)?.name ?: "–"}")
                        },
                        trailingContent = {
                            androidx.compose.foundation.layout.Row(
                                verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
                            ) {
                                // The core counts what the rule categorised (`match_count`).
                                Text("${r.matchCount}", style = MaterialTheme.typography.labelMedium)
                                androidx.compose.material3.IconButton(onClick = { vm.deleteRule(r.id) }) {
                                    Icon(Icons.Default.Delete, "Löschen")
                                }
                            }
                        },
                    )
                }
            }
        },
        confirmButton = {
            androidx.compose.foundation.layout.Row {
                // The core applies every enabled rule; a demo vault has no core and says so.
                androidx.compose.material3.TextButton(onClick = { vm.applyRules() }) { Text("Alle anwenden") }
                androidx.compose.material3.TextButton(onClick = { vm.clearRulePreview(); creating = true }) { Text("Neue Regel") }
            }
        },
        dismissButton = { androidx.compose.material3.TextButton(onClick = onDismiss) { Text("Fertig") } },
    )
}


/** Startup overlay: adaptive light/dark (system dark mode or 19:00-07:00), hero crab springs in, fades out after ~950 ms (`skip_intro` disables it). */
@Composable
private fun GiroCrabIntro(skip: Boolean, window: android.view.Window) {
    var show by rememberSaveable { mutableStateOf(!skip) }
    var entered by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        entered = true
        if (show) {
            kotlinx.coroutines.delay(950)
            show = false
        }
    }
    val hour = remember { java.util.Calendar.getInstance().get(java.util.Calendar.HOUR_OF_DAY) }
    val systemDark = androidx.compose.foundation.isSystemInDarkTheme()
    val dark = systemDark || hour >= 19 || hour < 7
    androidx.compose.runtime.DisposableEffect(window, show, dark, systemDark) {
        val controller = androidx.core.view.WindowCompat.getInsetsController(window, window.decorView)
        if (show) {
            controller.isAppearanceLightStatusBars = !dark
        }
        onDispose {
            if (show) {
                controller.isAppearanceLightStatusBars = !systemDark
            }
        }
    }
    val bg = androidx.compose.ui.graphics.Color(if (dark) 0xFF000000 else 0xFFF2F2F7)
    val fg = androidx.compose.ui.graphics.Color(if (dark) 0xFFF9FAFB else 0xFF111827)
    val sub = androidx.compose.ui.graphics.Color(if (dark) 0xFF9CA3AF else 0xFF6B7280)
    val scale by androidx.compose.animation.core.animateFloatAsState(
        if (entered) 1f else 0.82f,
        androidx.compose.animation.core.spring(dampingRatio = 0.6f, stiffness = 200f),
        label = "introScale",
    )
    val alpha by androidx.compose.animation.core.animateFloatAsState(
        if (entered) 1f else 0f,
        androidx.compose.animation.core.tween(500),
        label = "introAlpha",
    )
    androidx.compose.animation.AnimatedVisibility(
        visible = show,
        enter = androidx.compose.animation.EnterTransition.None,
        exit = androidx.compose.animation.fadeOut(androidx.compose.animation.core.tween(300)),
    ) {
        Box(
            Modifier.fillMaxSize().background(bg).clickable(enabled = false) {},
            contentAlignment = Alignment.Center,
        ) {
            Column(
                horizontalAlignment = Alignment.CenterHorizontally,
                modifier = Modifier.scale(scale).graphicsLayer { this.alpha = alpha },
            ) {
                androidx.compose.foundation.Image(
                    painter = androidx.compose.ui.res.painterResource(R.drawable.girocrab_crab),
                    contentDescription = null,
                    modifier = Modifier
                        .size(152.dp)
                        .shadow(16.dp, androidx.compose.foundation.shape.RoundedCornerShape(34.dp), clip = false),
                )
                Text(
                    "GiroCrab",
                    color = fg,
                    fontSize = 28.sp,
                    fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
                    modifier = Modifier.padding(top = 20.dp),
                )
                Text(
                    "Finanzen. Lokal. Verschlüsselt.",
                    color = sub,
                    fontSize = 14.sp,
                    modifier = Modifier.padding(top = 6.dp),
                )
            }
        }
    }
}

/** Ein frisches Gerät hat weder einen umwickelten Schlüssel noch eine Tresordatei (#1428/#1459). */
private fun isFreshVaultDevice(context: Context): Boolean {
    val keyNotSetUp = runCatching {
        VaultKeyStore(VaultKeyStore.defaultFile(context.filesDir)).state() == VaultKeyStore.State.NotSetUp
    }.getOrDefault(false)
    val noVaultFile = runCatching {
        val file = File(NativeVaultOpener().defaultVaultPath(context.filesDir))
        !file.isFile || file.length() == 0L
    }.getOrDefault(false)
    return keyNotSetUp && noVaultFile
}

/**
 * Reads the vault into the snapshot the screens show (#1429, 3.1) and hands the handle to the
 * ViewModel, which keeps it for the unlocked session and closes it on lock (#1880). A failure
 * after a successful open closes it here — nobody else owns it in that case — and is reported as
 * exactly that: the vault did open, only reading it back did not work.
 */
private fun adoptOwnSnapshot(vm: AppViewModel, vault: OwnVault, failure: String): String? = try {
    vm.adoptOwnVault(vault.snapshot(), vault)
    null
} catch (e: Throwable) {
    runCatching { vault.close() }
    "$failure (${e.javaClass.simpleName}: ${e.message})."
}

private fun describeImport(result: ImportResult): String = when (result) {
    is ImportResult.Imported -> {
        // Counting is only a proof that data arrived; the list itself follows with #1429.
        val count = try {
            result.vault.accountCount
        } finally {
            result.vault.close()
        }
        "Sicherung eingespielt: $count Konten."
    }
    ImportResult.RefusedByUser -> "Import abgebrochen — es wurde nichts geschrieben."
    ImportResult.Unavailable -> "Import ist auf diesem Gerät nicht verfügbar."
    is ImportResult.BiometricsMissing -> describeMissingBiometrics(result.canEnroll)
    is ImportResult.Failed -> result.message
}

private fun describeMissingBiometrics(canEnroll: Boolean): String = if (canEnroll) {
    "Der Tresor wird mit Fingerabdruck oder Gesicht geschützt, auf diesem Gerät ist aber noch nichts Passendes " +
        "eingerichtet. Richte es in den Einstellungen ein und versuche es dann noch einmal."
} else {
    "Dieses Gerät hat keinen Fingerabdruck- oder Gesichtssensor, der für den Tresor sicher genug ist. " +
        "Eine PIN allein reicht nicht."
}

/** Android 11 and later open the enrollment itself, older versions the security settings. */
private fun openBiometricEnrollment(context: Context) {
    val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
        Intent(Settings.ACTION_BIOMETRIC_ENROLL)
            .putExtra(Settings.EXTRA_BIOMETRIC_AUTHENTICATORS_ALLOWED, AndroidCipherPrompt.AUTHENTICATORS)
    } else {
        Intent(Settings.ACTION_SECURITY_SETTINGS)
    }
    try {
        context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        context.startActivity(Intent(Settings.ACTION_SETTINGS))
    }
}

private fun describe(result: UnlockResult): String? = when (result) {
    is UnlockResult.Opened -> {
        // `accountCount` throws when the handle is unusable; the handle is closed in `finally`
        // and a failing read or close becomes a message instead of crashing the main thread.
        var failure: Exception? = null
        var count = 0
        try {
            count = result.vault.accountCount
        } catch (e: Exception) {
            failure = e
        } finally {
            try {
                result.vault.close()
            } catch (e: Exception) {
                if (failure == null) failure = e
            }
        }
        val problem = failure
        if (problem != null) {
            "Tresor geöffnet, Kontenzahl nicht lesbar (${problem.javaClass.simpleName}: ${problem.message})"
        } else {
            "Tresor geöffnet: $count Konten."
        }
    }
    UnlockResult.NoVaultOnDevice ->
        "Auf diesem Gerät liegt noch kein Tresor. Lege ihn hier an — oder spiele eine Sicherung vom Desktop ein (dort über „Tresor sichern“ erzeugt)."
    UnlockResult.KeyInvalidated ->
        "Der Geräteschlüssel ist ungültig: neue Biometrie oder zurückgesetzte Gerätesperre. " +
            "Ohne ihn sind die Daten nicht lesbar — spiele eine Sicherung vom Desktop ein."
    is UnlockResult.BiometricsMissing -> describeMissingBiometrics(result.canEnroll)
    UnlockResult.VaultMissing ->
        "Die Tresordatei fehlt auf diesem Gerät. Nur eine Sicherung vom Desktop bringt die Daten zurück."
    // The soft lock is only a window: no message, the screen simply goes away.
    UnlockResult.SoftReleased -> null
    UnlockResult.Unavailable -> "Entsperren ist auf diesem Gerät nicht verfügbar."
    is UnlockResult.Refused -> result.message ?: "Entsperren abgebrochen."
}

/** Anzeigename einer SAF-Datei; ohne Spalte bleibt der letzte Pfadteil. */
private fun documentName(context: android.content.Context, uri: android.net.Uri): String {
    runCatching {
        context.contentResolver.query(
            uri,
            arrayOf(android.provider.OpenableColumns.DISPLAY_NAME),
            null,
            null,
            null,
        )?.use { cursor ->
            if (cursor.moveToFirst()) {
                val index = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                if (index >= 0) {
                    cursor.getString(index)?.takeIf { it.isNotBlank() }?.let { return safeDocumentFileName(it) }
                }
            }
        }
    }
    return safeDocumentFileName(uri.lastPathSegment)
}
