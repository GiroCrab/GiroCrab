import QtQuick
import QtWebEngine

// PrintSheet.swift › HTMLPrinter: WebKit lays out the report on the Mac. Here
// QtWebEngine does it with the same markup, stylesheet and paginator
// (PrintReport.qml) and writes a PDF, which cpp/printing.cpp sends to the
// print dialog. Main.qml loads this file only while printing, so the app
// still starts without QtWebEngine.
WebEngineView {
    id: view
    property string targetPath: ""
    /// the report as a private temp file (print_html_file), removed once it is loaded
    property string htmlName: ""
    /// why rendering failed before the page could load ("": the general message)
    property string failure: ""
    /// Rendering is done: `ok` = the PDF is at `targetPath`.
    signal finished(bool ok)

    // one A4 page at 96 dpi; never shown
    width: 794; height: 1123
    visible: false
    // nothing to remember, nothing to fetch: the report is a string with local images
    profile: WebEngineProfile { offTheRecord: true }
    settings.localContentCanAccessRemoteUrls: false
    settings.pluginsEnabled: false

    // Linux addition: a file instead of loadHtml(), which passes the report as a data: URL –
    // Chromium refuses those above 2 MB, a few thousand bookings.
    function render(html, path) {
        targetPath = path
        let file
        try {
            file = AppModel.core("print_html_file", { html: html })
        } catch (e) {
            failure = e.message   // e.g. a full temp folder, instead of the general message
            finished(false)
            return
        }
        htmlName = file.name
        url = file.url
    }
    function removeHtml() {
        if (htmlName === "") return
        try { AppModel.core("remove_print_html", { name: htmlName }) } catch (e) {}
        htmlName = ""
    }
    Component.onDestruction: removeHtml()

    onLoadingChanged: info => {
        if (info.status === WebEngineView.LoadSucceededStatus) {
            removeHtml()   // laid out: the page no longer needs the file
            printToPdf(targetPath, WebEngineView.A4, WebEngineView.Portrait)
        } else if (info.status === WebEngineView.LoadFailedStatus) {
            removeHtml()
            finished(false)
        }
    }
    onPdfPrintingFinished: (filePath, success) => finished(success)
}
