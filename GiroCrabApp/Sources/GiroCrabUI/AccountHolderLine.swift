/// Text der Inhaber-Zeile im Kontokopf. Ohne Inhaber ein Leerzeichen,
/// damit die Zeile ihre Höhe behält und die Filterzeile nicht springt (#2612).
func holderLineText(_ holder: String?) -> String {
    holder ?? " "
}
