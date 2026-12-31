// Settings that must be in place before QGuiApplication exists: QtWebEngine
// (bank consent pages, portal logins) shares the OpenGL context with Qt Quick.
#include <QtCore/QCoreApplication>
#include <QtQml/qqmldebug.h>
#include <QtQuick/QQuickWindow>
#include <QtQuick/QSGRendererInterface>

extern "C" void girocrab_prepare_qt()
{
    QCoreApplication::setAttribute(Qt::AA_ShareOpenGLContexts);
    QQuickWindow::setGraphicsApi(QSGRendererInterface::OpenGL);
    // GIROCRAB_QML_PROFILE=1: allow Qt's QML profiler / debugger to attach
    // (`qmlprofiler -o trace.qtd -- girocrab`). Off by default: a debug server
    // must never be reachable in normal use.
    if (qEnvironmentVariableIsSet("GIROCRAB_QML_PROFILE"))
        QQmlDebuggingEnabler::enableDebugging(true);
}

#include <QtGui/QGuiApplication>
#include <QtGui/QImage>
#include <QtQuick/QQuickWindow>

// Screenshot.swift: the whole window, sheets and popups included (they live
// in the overlay layer, which Item::grabToImage does not see).
extern "C" bool girocrab_grab_window(const char *path)
{
    for (QWindow *w : QGuiApplication::topLevelWindows()) {
        if (auto *q = qobject_cast<QQuickWindow *>(w); q && q->isVisible())
            return q->grabWindow().save(QString::fromUtf8(path));
    }
    return false;
}

#include <QtWidgets/QApplication>
#include <QtCore/QSettings>
#include <QtGui/QIcon>
#include <QtGui/QStyleHints>

// Demo runs keep QSettings (and QML QtCore.Settings) in a throw-away directory so the
// installed app's ~/.config/GiroCrab/GiroCrab.conf is never modified.
extern "C" void girocrab_set_settings_dir(const char *path)
{
    QSettings::setPath(QSettings::NativeFormat, QSettings::UserScope, QString::fromUtf8(path));
}

// A QApplication (not only QGuiApplication): the print dialog (QPrintDialog,
// printing.cpp) is a widget. argc/argv must outlive the application.
static int s_argc = 0;
extern "C" void girocrab_create_app(int argc, char **argv, const char *version)
{
    s_argc = argc;
    new QApplication(s_argc, argv);
    QCoreApplication::setApplicationName(QStringLiteral("GiroCrab"));
    QCoreApplication::setOrganizationName(QStringLiteral("GiroCrab"));
    QCoreApplication::setOrganizationDomain(QStringLiteral("girocrab.de"));
    QCoreApplication::setApplicationVersion(QString::fromUtf8(version));
    // Wayland: ties the window to de.girocrab.GiroCrab.desktop (icon, task bar entry)
    QGuiApplication::setDesktopFileName(QStringLiteral("de.girocrab.GiroCrab"));
    QGuiApplication::setWindowIcon(QIcon::fromTheme(QStringLiteral("de.girocrab.GiroCrab")));
    // SF.qml maps SF Symbols to Breeze icon names. Other themes (GNOME's Adwaita)
    // lack most of them, so Breeze fills the gaps; the desktop's theme stays first.
    QIcon::setFallbackThemeName(QStringLiteral("breeze"));
    // LaunchOptions.swift `--dark` / `--light`: force the appearance (README screenshots).
    const QStringList args = QCoreApplication::arguments();
    // Qt Quick Controls get their palette from Theme.forcedPalette (the KDE colour
    // scheme does not follow this request).
    // QStyleHints::setColorScheme exists since Qt 6.8; before that Theme.qml alone forces it.
#if QT_VERSION >= QT_VERSION_CHECK(6, 8, 0)
    if (args.contains(QStringLiteral("--dark")))
        QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Dark);
    else if (args.contains(QStringLiteral("--light")))
        QGuiApplication::styleHints()->setColorScheme(Qt::ColorScheme::Light);
#else
    Q_UNUSED(args);
#endif
}

extern "C" int girocrab_exec_app()
{
    return QApplication::exec();
}

// Called after the QML engine is gone: run the pending deleteLater()s while
// every plugin (Kirigami & co.) is still loaded, then delete the application.
// Left to the exit handlers, those deletions crash in libKirigamiPlatform.
extern "C" void girocrab_destroy_app()
{
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    delete QCoreApplication::instance();
}

// Settings / Abruf-Protokoll / Hilfe are separate top-level windows:
// `--screenshot` with `--demo-settings` & co. grabs the one with this title.
extern "C" bool girocrab_grab_window_titled(const char *path, const char *title)
{
    const QString wanted = QString::fromUtf8(title);
    for (QWindow *w : QGuiApplication::topLevelWindows()) {
        if (auto *q = qobject_cast<QQuickWindow *>(w); q && q->isVisible() && q->title() == wanted)
            return q->grabWindow().save(QString::fromUtf8(path));
    }
    return false;
}

#include <QtCore/QMimeData>
#include <QtCore/QTimer>
#include <QtGui/QClipboard>

// VaultKeyManager.copyToPasteboard: the vault key leaves the clipboard after
// 60 s unless something else was copied meanwhile. Only plain text plus
// `x-kde-passwordManagerHint: secret`, so Klipper & co. keep no history of it
// (the counterpart of the concealed/transient pasteboard types on macOS).
extern "C" void girocrab_copy_secret(const char *text)
{
    QClipboard *cb = QGuiApplication::clipboard();
    const QString s = QString::fromUtf8(text);
    auto *data = new QMimeData;
    data->setText(s);
    data->setData(QStringLiteral("x-kde-passwordManagerHint"), QByteArrayLiteral("secret"));
    cb->setMimeData(data);
    QTimer::singleShot(60000, cb, [s]() {
        QClipboard *c = QGuiApplication::clipboard();
        if (c->text() == s)
            c->clear();
    });
}

// ClipboardPaymentCheck (#663): true when the clipboard entry is marked secret by a password
// manager: `x-kde-passwordManagerHint: secret` (KDE convention, also set by KeePassXC) or the
// macOS pasteboard markers `org.nspasteboard.ConcealedType` / `TransientType` (KeePassXC and
// others set them on every platform). Only the mime types are looked at, never the content.
extern "C" bool girocrab_clipboard_concealed()
{
    const QMimeData *data = QGuiApplication::clipboard()->mimeData();
    if (!data)
        return false;
    return data->data(QStringLiteral("x-kde-passwordManagerHint")).trimmed() == "secret"
        || data->hasFormat(QStringLiteral("org.nspasteboard.ConcealedType"))
        || data->hasFormat(QStringLiteral("org.nspasteboard.TransientType"));
}

#include <QtGui/QPainter>

// BugReport.compose (#301): the captured picture with black boxes over the
// user's marks (unit rectangles x, y, width, height; origin top left), as PNG.
extern "C" bool girocrab_compose_report(const char *base, const double *masks, size_t count, const char *out)
{
    QImage image(QString::fromUtf8(base));
    if (image.isNull())
        return false;
    image = image.convertToFormat(QImage::Format_ARGB32);
    QPainter p(&image);
    const QRectF full(0, 0, image.width(), image.height());
    for (size_t i = 0; i < count; ++i) {
        const double *m = masks + 4 * i;
        const QRectF r(m[0] * full.width(), m[1] * full.height(), m[2] * full.width(), m[3] * full.height());
        p.fillRect(r.toAlignedRect().intersected(full.toRect()), Qt::black);
    }
    p.end();
    return image.save(QString::fromUtf8(out), "PNG");
}

#include <QtCore/QJsonArray>
#include <QtCore/QJsonDocument>
#include <QtCore/QJsonObject>
#include <QtGui/QColor>
#include <QtGui/QPainterPath>

// BugReport.snapshot (#384): the main window's picture with the dialogs over it, drawn at
// their place on one canvas, bottom up. `spec` is JSON (pixels, origin top left):
// { "width", "height", "background": "#rrggbb",
//   "layers": [ { "image": path, "x", "y", "width", "height", "radius" }   a window or a dialog
//             | { "fill": "#aarrggbb", "x", "y", "width", "height", "radius" } ] }  dim, covered input
// Fail closed: a picture that cannot be read leaves no image at all.
extern "C" bool girocrab_compose_capture(const char *spec, const char *out)
{
    const QJsonObject s = QJsonDocument::fromJson(QByteArray(spec)).object();
    const int width = s.value(QStringLiteral("width")).toInt();
    const int height = s.value(QStringLiteral("height")).toInt();
    if (width <= 0 || height <= 0 || width > 32768 || height > 32768)
        return false;
    QImage canvas(width, height, QImage::Format_ARGB32_Premultiplied);
    canvas.fill(QColor(s.value(QStringLiteral("background")).toString(QStringLiteral("#ffffff"))));
    QPainter p(&canvas);
    p.setRenderHint(QPainter::Antialiasing);
    p.setRenderHint(QPainter::SmoothPixmapTransform);
    for (const QJsonValue &v : s.value(QStringLiteral("layers")).toArray()) {
        const QJsonObject l = v.toObject();
        const QRectF r(l.value(QStringLiteral("x")).toDouble(), l.value(QStringLiteral("y")).toDouble(),
                       l.value(QStringLiteral("width")).toDouble(), l.value(QStringLiteral("height")).toDouble());
        if (l.contains(QStringLiteral("image"))) {
            const QImage image(l.value(QStringLiteral("image")).toString());
            if (image.isNull())
                return false;
            // a grabbed item has no alpha: what lies outside a card's rounded corners
            // comes out black, so the corners are cut away again
            const double radius = l.value(QStringLiteral("radius")).toDouble();
            p.save();
            if (radius > 0) {
                QPainterPath clip;
                clip.addRoundedRect(r, radius, radius);
                p.setClipPath(clip);
            }
            p.drawImage(r, image);
            p.restore();
        } else {
            const QColor color(l.value(QStringLiteral("fill")).toString());
            if (!color.isValid())
                return false;
            const double radius = l.value(QStringLiteral("radius")).toDouble();
            p.setPen(Qt::NoPen);
            p.setBrush(color);
            p.drawRoundedRect(r, radius, radius);
        }
    }
    p.end();
    return canvas.save(QString::fromUtf8(out), "PNG");
}

// BugReport.copyToPasteboard: the finished picture on the clipboard, so it
// can be pasted into the issue.
extern "C" bool girocrab_copy_image(const char *path)
{
    const QImage image(QString::fromUtf8(path));
    if (image.isNull())
        return false;
    QGuiApplication::clipboard()->setImage(image);
    return true;
}
