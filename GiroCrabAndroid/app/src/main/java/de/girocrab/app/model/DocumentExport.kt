package de.girocrab.app.model

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File
import java.io.IOException

/**
 * 4.1c: Kopiert den im Zwischenspeicher erzeugten Exportbaum (Unterordner, Jahresordner, Dateien)
 * über den vom SAF-Ordner-Picker gelieferten Baum in das Ziel. Ordner und Dateien entstehen mit
 * `DocumentsContract`; die Dateinamen bleiben wie vom Kern geschrieben. Liefert die Zahl der
 * kopierten Dateien. Ein leerer oder nicht beschreibbarer Baum wirft, statt Erfolg zu melden.
 */
fun copyExportedDocumentsToTree(
    resolver: ContentResolver,
    treeUri: Uri,
    sourceDir: File,
): Int {
    val rootId = DocumentsContract.getTreeDocumentId(treeUri)
    var copied = 0

    fun copyDir(dir: File, parentId: String) {
        val children = dir.listFiles()?.sortedBy { it.name } ?: return
        for (child in children) {
            val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentId)
            if (child.isDirectory) {
                val created = DocumentsContract.createDocument(
                    resolver,
                    parentUri,
                    DocumentsContract.Document.MIME_TYPE_DIR,
                    child.name,
                ) ?: throw IOException("Ordner „${child.name}“ lässt sich im Ziel nicht anlegen")
                copyDir(child, DocumentsContract.getDocumentId(created))
            } else {
                val created = DocumentsContract.createDocument(
                    resolver,
                    parentUri,
                    exportMimeType(child.name),
                    child.name,
                ) ?: throw IOException("Datei „${child.name}“ lässt sich im Ziel nicht anlegen")
                // Eine halb geschriebene Zieldatei darf nicht im gewählten Ordner bleiben: ein
                // erneuter Export erzeugt sonst eine umbenannte Kopie statt eines sauberen Retrys.
                try {
                    val output = resolver.openOutputStream(created)
                        ?: throw IOException("Datei „${child.name}“ lässt sich im Ziel nicht öffnen")
                    output.use { out ->
                        child.inputStream().use { input -> input.copyTo(out) }
                    }
                } catch (e: Exception) {
                    runCatching { DocumentsContract.deleteDocument(resolver, created) }
                        .onFailure { cleanup -> e.addSuppressed(cleanup) }
                    throw e
                }
                copied++
            }
        }
    }

    copyDir(sourceDir, rootId)
    return copied
}

private fun exportMimeType(fileName: String): String = when (fileName.substringAfterLast('.', "").lowercase()) {
    "pdf" -> "application/pdf"
    "png" -> "image/png"
    "jpg", "jpeg" -> "image/jpeg"
    "heic" -> "image/heic"
    else -> "application/octet-stream"
}
