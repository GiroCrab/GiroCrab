import QtQuick

// RootView.swift › MacLaunchBackground: full-window background of the start and lock screen,
// soft light surface (#F8FAFC to #EEF2F6) in Light Mode, deep slate navy (#0B1120 to #162033)
// in Dark Mode, top to bottom.
Rectangle {
    gradient: Gradient {
        GradientStop { position: 0; color: Theme.dark ? "#0B1120" : "#F8FAFC" }
        GradientStop { position: 1; color: Theme.dark ? "#162033" : "#EEF2F6" }
    }
}
