package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.DirectDebitMandate
import de.girocrab.app.model.MandateScheme
import de.girocrab.app.model.batchAccounts
import de.girocrab.app.model.debitAccounts
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pure validation of the batch editor and the collection sheet (the core repeats every check). */
class PaymentDraftValidationTest {

    @Test
    fun aValidBatchRowBecomesACorePayment() {
        val row = BatchRowDraft(
            name = "  Anna Becker  ",
            iban = "DE89 3704 0044 0532 0130 00",
            bic = "",
            amountText = "1.234,56",
            purpose = "  Beitrag 2026  ",
        )

        assertTrue(row.isValid)
        assertNull(row.error)
        val payment = row.toPayment()
        assertNotNull(payment)
        assertEquals("Anna Becker", payment!!.name)
        assertEquals("DE89370400440532013000", payment.iban)
        assertNull("an empty BIC is optional", payment.bic)
        assertEquals(123_456L, payment.amountCents)
        assertEquals("Beitrag 2026", payment.purpose)
    }

    @Test
    fun everyBatchFieldIsValidatedLikeTheCore() {
        assertTrue(BatchRowDraft(name = "", iban = "DE89370400440532013000", amountText = "1,00").error!!.contains("Empfänger"))
        assertTrue(
            BatchRowDraft(name = "x".repeat(71), iban = "DE89370400440532013000", amountText = "1,00")
                .error!!.contains("70"),
        )
        assertTrue(
            BatchRowDraft(name = "Anna", iban = "DE00370400440532013000", amountText = "1,00")
                .error!!.contains("IBAN"),
        )
        assertTrue(BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = "0,00").error!!.contains("0"))
        assertTrue(
            BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = "1000000000,00")
                .error!!.contains("SEPA"),
        )
        assertTrue(
            BatchRowDraft(
                name = "Anna",
                iban = "DE89370400440532013000",
                amountText = "1,00",
                purpose = "x".repeat(141),
            ).error!!.contains("140"),
        )
    }

    @Test
    fun oversizedAndExponentAmountsFailBothNewCallersInline() {
        val overflow = "184467440737095516,17"
        val batch = BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = overflow)
        assertNull("overflow must not wrap to 1 cent", batch.cents)
        assertNotNull(batch.amountError)
        assertFalse(batch.isValid)

        val line = CollectionLineDraft(
            mandateId = 11L, debtorName = "Anna", reference = "M-1", nextSequence = "FRST",
            included = true, amountText = overflow, purpose = "Beitrag", lastCollection = false,
        )
        assertNull("overflow must not wrap to 1 cent", line.cents)
        assertNotNull(line.error)
        assertNull(line.toItem())

        assertNotNull(
            BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = "1e2147483647").amountError,
        )
        assertNotNull(
            CollectionLineDraft(
                mandateId = 11L, debtorName = "Anna", reference = "M-1", nextSequence = "FRST",
                included = true, amountText = "1e2147483647", purpose = "Beitrag", lastCollection = false,
            ).error,
        )
    }

    @Test
    fun theDraftNamesTheFirstFaultyRowAndBuildsTheRequest() {
        val invalid = BatchTransferDraft(
            accountId = "1",
            rows = listOf(
                BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = "1,00"),
                BatchRowDraft(name = "", iban = "DE89370400440532013000", amountText = "2,00"),
            ),
        )
        assertTrue(invalid.problem()!!.startsWith("Zeile 2:"))
        assertNull("an invalid draft has no request", invalid.toRequest())

        val valid = BatchTransferDraft(
            accountId = "1",
            rows = listOf(BatchRowDraft(name = "Anna", iban = "DE89370400440532013000", amountText = "1,00")),
            batchBooking = false,
            executionDate = LocalDate.parse("2026-12-30"),
        )
        assertNull(valid.problem())
        val request = valid.toRequest()!!
        assertEquals(1L, request.accountId)
        assertEquals(1, request.payments.size)
        assertFalse(request.batchBooking)
        assertEquals("2026-12-30", request.executionDate)
        assertEquals(100L, valid.totalCents)
        assertEquals("1 von 1 Zahlungen gültig", batchRowSummary(valid.rows))
    }

    @Test
    fun batchAndDebitAccountsMatchTheConnectorGates() {
        val accounts = listOf(
            account("1", AccountKind.Giro, ConnectorKind.FinTS, "DE89370400440532013000"),
            account("2", AccountKind.Savings, ConnectorKind.FinTS, "DE89370400440532013000"),
            account("3", AccountKind.CreditCard, ConnectorKind.FinTS, "DE89370400440532013000"),
            account("4", AccountKind.Giro, ConnectorKind.EnableBanking, "DE89370400440532013000"),
            account("5", AccountKind.Giro, ConnectorKind.FinTS, null),
            account("6", AccountKind.Depot, ConnectorKind.FinTS, "DE89370400440532013000"),
            account("7", AccountKind.Giro, ConnectorKind.FinTS, "DE89370400440532013000", archived = true),
        )

        assertEquals(listOf("1", "2", "3"), batchAccounts(accounts).map { it.id })
        assertEquals(listOf("1"), debitAccounts(accounts).map { it.id })
    }

    @Test
    fun collectionLinesTakeOnlyActiveCollectableMandates() {
        val mandates = listOf(
            mandate(id = "11", active = true, oneOff = false, lastCollected = null, defaultCents = 1250),
            mandate(id = "12", active = true, oneOff = true, lastCollected = null, defaultCents = 0),
            mandate(id = "13", active = true, oneOff = true, lastCollected = LocalDate.parse("2026-01-01"), defaultCents = 500),
            mandate(id = "14", active = false, oneOff = false, lastCollected = null, defaultCents = 500),
            mandate(id = "15", active = true, oneOff = false, lastCollected = null, defaultCents = 500, accountId = "2"),
        )

        val lines = collectionLines(mandates, "1")

        assertEquals(listOf(11L, 12L), lines.map { it.mandateId })
        assertEquals("12,50", lines[0].amountText)
        assertEquals("", lines[1].amountText)
        assertTrue("a line without a default amount is invalid until typed", lines[1].error != null)
        assertNull(lines[0].error)
    }

    @Test
    fun collectionItemsSkipInvalidLinesAndOnlyMarkRecurringLastCollections() {
        val lines = listOf(
            CollectionLineDraft(11, "Anna", "M-1", "FRST", included = true, amountText = "12,50", purpose = " A ", lastCollection = true),
            CollectionLineDraft(12, "Jonas", "M-2", "RCUR", included = true, amountText = "25,00", purpose = "B", lastCollection = true),
            CollectionLineDraft(13, "Mia", "M-3", "FRST", included = true, amountText = "", purpose = "C", lastCollection = false),
            CollectionLineDraft(14, "Paul", "M-4", "FRST", included = false, amountText = "10,00", purpose = "D", lastCollection = false),
        )

        val items = collectionItems(lines)

        assertEquals(listOf(11L, 12L), items.map { it.mandateId })
        assertEquals("A", items[0].purpose)
        assertFalse("FNAL only makes sense for a recurring mandate", items[0].lastCollection)
        assertTrue(items[1].lastCollection)
        assertEquals(1250L, items[0].amountCents)
    }

    private fun account(
        id: String,
        kind: AccountKind,
        connector: ConnectorKind,
        iban: String?,
        archived: Boolean = false,
    ) = Account(
        id = id,
        groupId = "g",
        bankName = "Musterbank",
        name = "Konto $id",
        iban = iban,
        kind = kind,
        balanceCents = 0,
        connector = connector,
        archived = archived,
    )

    private fun mandate(
        id: String,
        active: Boolean,
        oneOff: Boolean,
        lastCollected: LocalDate?,
        defaultCents: Long,
        accountId: String = "1",
    ) = DirectDebitMandate(
        id = id,
        accountId = accountId,
        debtorName = "Debtor $id",
        debtorIban = "DE44500105175407324931",
        reference = "M-$id",
        signedDate = LocalDate.parse("2026-01-02"),
        scheme = MandateScheme.Core,
        oneOff = oneOff,
        defaultAmountCents = defaultCents,
        defaultPurpose = "Beitrag",
        note = "",
        active = active,
        lastCollected = lastCollected,
        nextSequence = "FRST",
    )
}
