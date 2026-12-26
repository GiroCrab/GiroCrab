👋 Danke für dein Issue, @@AUTHOR@@!

💡 **Lust, dieses Ticket (#@@NUM@@) direkt selbst mit KI-Unterstützung als Pull Request umzusetzen?**
Wir haben dafür eine interaktive Schritt-für-Schritt-Anleitung und ein kurzes 10-Sekunden-Video gebaut – schau mal hier rein (läuft direkt im Browser inkl. Prompt-Kopierfunktion):
👉 [**Interaktive Mitbau-Anleitung öffnen (In 4 Schritten mit KI zum eigenen PR)**](https://girocrab.de/girocrab_mitbau_anleitung.html)
🎬 [**10s Promo-Animation mit Sound ansehen**](https://girocrab.de/girocrab_10s_promo_video.html)

**Kurzfassung für #@@NUM@@:**
0. **Kurz Bescheid geben:** Antworte kurz hier im Issue (*„Ich übernehme das“*), damit wir es dir zuweisen und niemand doppelt arbeitet (`CONTRIBUTING.md`).
1. **Claude Code**, **Cursor** oder **Codex** öffnen und `https://github.com/GiroCrab/GiroCrab.git` forken & klonen.
2. **Diesen Prompt in deine KI kopieren:**
   ```text
   Lies CLAUDE.md und CONTRIBUTING.md und setze Issue #@@NUM@@ um: Prüfe zuerst die Architektur-, Privacy- (.sensitive()) und Performance-Regeln, schlage einen sauberen Plan vor und implementiere ihn danach inkl. Tests. Führe anschließend cargo test / swift test sowie alle Linter (scripts/lint-*.sh, scripts/xcstrings.py check) aus und starte die App zur Kontrolle im Demo-Modus mit GIROCRAB_DEMO_SEED=1.
   ```
3. **Wenn es in der Demo-Vorschau gut aussieht, einfach eingeben:**
   ```text
   Erstelle einen neuen Branch, committe die Änderungen mit den AI-Attribution-Trailern und öffne einen Pull Request für #@@NUM@@ inklusive des "### 🤖 AI Process Reflection"-Blocks (mit Security-Check und Perf-Check).
   ```

*(Natürlich völlig freiwillig – allein das Melden des Issues hilft uns schon enorm weiter! 🦀 / English summary: Feel free to turn this issue into a PR using AI tools with `CLAUDE.md` and `CONTRIBUTING.md`!)*
