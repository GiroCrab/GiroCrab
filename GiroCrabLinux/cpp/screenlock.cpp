// Whether the desktop's screen is locked (#3641, the counterpart of CGSSessionScreenIsLocked and
// the lock notifications in PSD2Consent.swift): asks the screen locker on the session bus (KDE and
// others: org.freedesktop.ScreenSaver, GNOME: org.gnome.ScreenSaver) and logind's LockedHint.
// Only asked, never started; a desktop without any of them counts as unlocked.
#include <QtCore/QVariant>
#include <QtDBus/QDBusConnection>
#include <QtDBus/QDBusMessage>
#include <QtDBus/QDBusVariant>

namespace {

QVariant ask(const QDBusConnection &bus, const char *service, const char *path, const char *interface,
             const char *method, const QVariantList &arguments = {})
{
    if (!bus.isConnected())
        return {};
    QDBusMessage call = QDBusMessage::createMethodCall(QString::fromLatin1(service), QString::fromLatin1(path),
                                                       QString::fromLatin1(interface), QString::fromLatin1(method));
    call.setAutoStartService(false);
    call.setArguments(arguments);
    const QDBusMessage reply = bus.call(call, QDBus::Block, 2000);
    if (reply.type() != QDBusMessage::ReplyMessage || reply.arguments().isEmpty())
        return {};
    return reply.arguments().constFirst();
}

} // namespace

extern "C" bool girocrab_screen_locked()
{
    const QDBusConnection session = QDBusConnection::sessionBus();
    if (ask(session, "org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver", "GetActive").toBool()
        || ask(session, "org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver", "GetActive").toBool())
        return true;
    const QVariant hint = ask(QDBusConnection::systemBus(), "org.freedesktop.login1", "/org/freedesktop/login1/session/auto",
                              "org.freedesktop.DBus.Properties", "Get",
                              { QStringLiteral("org.freedesktop.login1.Session"), QStringLiteral("LockedHint") });
    return hint.value<QDBusVariant>().variant().toBool();
}
