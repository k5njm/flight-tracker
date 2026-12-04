import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Panel {
  id: root
  moduleName: "nick.flight-tracker"
  ipcTarget: "nick.flight-tracker"
  manageIpc: false
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  readonly property string binaryPath: Quickshell.env("HOME") + "/.local/bin/flight-tracker"
  readonly property color foreground: Color.popups.text
  readonly property color muted: Qt.rgba(foreground.r, foreground.g, foreground.b, 0.58)
  readonly property color subtleBg: Qt.rgba(foreground.r, foreground.g, foreground.b, 0.08)
  readonly property color accent: Commons.Color.accent
  readonly property color urgent: bar ? bar.urgent : Commons.Color.urgent
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family

  readonly property string barDisplay: String(setting("barDisplay", "Icon"))
  readonly property int closedRefreshMs: Math.max(15, Number(setting("refreshIntervalSec", 60))) * 1000
  readonly property int openRefreshMs: Math.max(10, Number(setting("openRefreshSec", 20))) * 1000

  property var data: null
  property bool loading: false
  property string errorText: ""
  property string sourceMode: "auto"
  property string draftFlight: ""
  property string draftInbound: ""
  property var pendingArgs: null

  readonly property bool hasFlight: !!(data && data.has_flight)
  readonly property bool hasDelayAlert: !!(data && data.faa && data.faa.alerts && data.faa.alerts.length > 0)
  readonly property bool isLiveInflight: !!(data && data.telemetry)
  readonly property bool isWifi: !!(data && data.wifi)
  readonly property bool hasLiveInbound: !!(data && data.inbound && data.inbound.live)

  readonly property real progressFraction: {
    if (!data) return 0
    if (data.telemetry && data.telemetry.percent_complete !== null && data.telemetry.percent_complete !== undefined) {
      return Math.max(0, Math.min(1, Number(data.telemetry.percent_complete) / 100))
    }
    if (data.inbound && data.inbound.progress_pct !== null && data.inbound.progress_pct !== undefined) {
      return Math.max(0, Math.min(1, Number(data.inbound.progress_pct) / 100))
    }
    return 0
  }

  readonly property string heroTitle: {
    if (!hasFlight) return "Flight Tracker"
    var flt = String(data.flight || "")
    var dep = data.departure ? String(data.departure.code || "") : ""
    var arr = data.arrival ? String(data.arrival.code || "") : ""
    if (dep !== "" && dep !== "???" && arr !== "" && arr !== "???") {
      return flt + "  " + dep + " \u2192 " + arr
    }
    return flt !== "" ? flt : "Flight Tracker"
  }

  readonly property string heroMeta: {
    if (loading && !data) return "FETCHING FLIGHT DATA"
    if (errorText !== "" && !data) return errorText
    if (!hasFlight) return "NO FLIGHT SELECTED"
    if (isWifi) return "ONBOARD WI-FI \u00b7 " + String(data.wifi.provider || "LIVE")
    return String(data.phase_label || "TRACKING")
  }

  readonly property string heroDetail: {
    if (!hasFlight) return ""
    if (data.telemetry && data.telemetry.percent_complete !== null && data.telemetry.percent_complete !== undefined) {
      return String(data.telemetry.percent_complete) + "%"
    }
    if (hasLiveInbound && data.inbound.progress_pct !== null && data.inbound.progress_pct !== undefined) {
      return "INB " + String(data.inbound.progress_pct) + "%"
    }
    if (data.departure && data.departure.countdown_minutes !== null && data.departure.countdown_minutes !== undefined) {
      var m = Number(data.departure.countdown_minutes)
      if (m > 0) {
        var h = Math.floor(m / 60)
        var rem = m % 60
        return h > 0 ? ("T-" + h + "h" + (rem < 10 ? "0" : "") + rem + "m") : ("T-" + rem + "m")
      }
    }
    return ""
  }

  readonly property string barCompactLabel: {
    if (barDisplay !== "Compact" || !hasFlight) return ""
    var flt = String(data.flight || "")
    if (data.telemetry && data.telemetry.time_remaining) return flt + " " + String(data.telemetry.time_remaining)
    if (hasLiveInbound && data.inbound.eta_min !== null && data.inbound.eta_min !== undefined) {
      return flt + " " + String(data.inbound.progress_pct || 0) + "%"
    }
    return flt
  }

  function safeStr(v, fallback) {
    if (v === null || v === undefined) return fallback
    var s = String(v).trim()
    return s === "" ? fallback : s
  }

  function formatDelay(mins) {
    if (mins === null || mins === undefined) return ""
    var n = Number(mins)
    if (!isFinite(n)) return ""
    if (n === 0) return " (on time)"
    return n > 0 ? (" (+" + n + "m)") : (" (" + n + "m)")
  }

  function formatDuration(mins) {
    if (mins === null || mins === undefined) return "--"
    var n = Math.max(0, Math.round(Number(mins)))
    var h = Math.floor(n / 60)
    var m = n % 60
    return h > 0 ? (h + "h " + (m < 10 ? "0" : "") + m + "m") : (m + "m")
  }

  function formatTermGate(ep) {
    if (!ep) return "--"
    var parts = []
    if (ep.terminal) parts.push("T" + String(ep.terminal))
    if (ep.gate) parts.push("Gate " + String(ep.gate))
    if (ep.runway) parts.push("Rwy " + String(ep.runway))
    return parts.length > 0 ? parts.join(" \u00b7 ") : "--"
  }

  function formatFaaSummary() {
    if (!data || !data.faa || !data.faa.checked) return "--"
    if (data.faa.alerts && data.faa.alerts.length > 0) {
      var a = data.faa.alerts[0]
      return String(a.airport || "") + ": " + String(a.summary || "Delay")
    }
    var d = data.departure ? safeStr(data.departure.code, "") : ""
    var a2 = data.arrival ? safeStr(data.arrival.code, "") : ""
    if (d !== "" && a2 !== "") return d + " OK \u00b7 " + a2 + " OK"
    return "Normal"
  }

  function formatSourcesLine() {
    if (!data || !data.sources || data.sources.length === 0) return "Probing sources..."
    var parts = []
    for (var i = 0; i < data.sources.length; i++) {
      var s = data.sources[i]
      var sym = s.health === "Available" ? "\u25cf" : (s.health === "HardwareOnly" ? "\u25d0" : (s.health === "Disabled" ? "\u2715" : "\u25cb"))
      parts.push(String(s.tag || "") + sym)
    }
    if (data.opensky_credits !== null && data.opensky_credits !== undefined) {
      parts.push("OS:" + String(data.opensky_credits))
    }
    return parts.join("  ")
  }

  function buildArgs(flightOverride, inboundOverride, saveFlag) {
    var args = [root.binaryPath]
    var flt = String(flightOverride || "").trim()
    if (flt !== "") args.push(flt)
    var inb = String(inboundOverride || "").trim().toUpperCase()
    if (inb !== "") {
      if ((inb.indexOf("N") === 0 && inb.length >= 4 && /\d/.test(inb.charAt(1))) || inb.indexOf("-") !== -1) {
        args.push("--reg")
        args.push(inb)
      } else {
        args.push("--inbound")
        args.push(inb)
      }
    }
    args.push("--source")
    args.push(root.sourceMode)
    args.push("--json")
    if (saveFlag) args.push("--save")
    return args
  }

  function triggerFetch(customArgs) {
    var args = customArgs || buildArgs("", "", false)
    if (fetchProc.running) {
      root.pendingArgs = args
      return
    }
    root.loading = true
    root.errorText = ""
    fetchProc.stdoutBuf = ""
    fetchProc.command = args
    fetchProc.running = true
  }

  function submitFlight() {
    var flt = root.draftFlight.trim()
    if (flt === "") return
    triggerFetch(buildArgs(flt, root.draftInbound.trim(), true))
  }

  function launchTui() {
    root.close()
    Quickshell.execDetached(["foot", "-e", root.binaryPath, "--source", root.sourceMode])
  }

  onOpenedChanged: {
    if (opened) {
      if (data && data.flight && draftFlight === "") draftFlight = String(data.flight)
      triggerFetch(null)
    }
  }

  Component.onCompleted: {
    triggerFetch(null)
  }

  Process {
    id: fetchProc
    property string stdoutBuf: ""

    stdout: SplitParser {
      splitMarker: ""
      onRead: function(chunk) {
        if (fetchProc.stdoutBuf.length < 131072) {
          fetchProc.stdoutBuf += chunk
        }
      }
    }

    onExited: function(exitCode) {
      root.loading = false
      if (exitCode === 0 && fetchProc.stdoutBuf.trim() !== "") {
        try {
          var parsed = JSON.parse(fetchProc.stdoutBuf.trim())
          root.data = parsed
          root.errorText = ""
          if (parsed.flight && root.draftFlight === "") {
            root.draftFlight = String(parsed.flight)
          }
        } catch (e) {
          root.errorText = "Parse error"
        }
      } else if (!root.data) {
        root.errorText = "Fetch failed"
      }

      if (root.pendingArgs) {
        var next = root.pendingArgs
        root.pendingArgs = null
        root.triggerFetch(next)
      }
    }
  }

  Timer {
    interval: root.opened ? root.openRefreshMs : root.closedRefreshMs
    repeat: true
    running: true
    onTriggered: root.triggerFetch(null)
  }

  ShellIpc {
    target: root.ipcTarget
    function open(): void { root.open() }
    function close(): void { root.close() }
    function show(): void { root.open() }
    function hide(): void { root.close() }
    function toggle(): void { root.toggle() }
    function refresh(): string { root.triggerFetch(null); return "ok" }
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    active: root.opened
    text: "\udb80\udc1d"
    labelText: root.barCompactLabel
    foreground: root.hasDelayAlert
      ? root.urgent
      : (root.isWifi || root.isLiveInflight ? root.accent : root.barForeground)
    tooltipText: root.hasFlight ? (root.heroTitle + " \u2014 " + root.heroMeta) : "Flight Tracker"

    onPressed: function(buttonCode) {
      if (buttonCode === Qt.RightButton) root.launchTui()
      else if (buttonCode === Qt.MiddleButton) root.triggerFetch(null)
      else root.toggle()
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    focusTarget: panel.loadedContent
    contentWidth: panel.fittedContentWidth(Style.space(410))
    contentHeight: panel.fittedContentHeight(panel.loadedContentHeight, Style.space(580))

    content: PanelKeyCatcher {
      id: keyCatcher
      implicitHeight: column.implicitHeight
      anchors.fill: parent
      onCloseRequested: root.close()
      onTabRequested: function(direction) { root.switchPanel(direction) }

      Flickable {
        id: panelFlick
        anchors.fill: parent
        contentWidth: width
        contentHeight: column.implicitHeight
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        flickableDirection: Flickable.VerticalFlick
        interactive: contentHeight > height
        ScrollBar.vertical: ScrollBar { policy: ScrollBar.AsNeeded }

        Column {
          id: column
          width: panelFlick.width
          spacing: Style.space(12)

          // 1. Hero header (matches Tailscale / Network panel rhythm)
          PanelHero {
            id: hero
            width: parent.width
            title: root.heroTitle
            meta: root.heroMeta
            detail: root.heroDetail
            foreground: root.foreground
            fontFamily: root.fontFamily
            iconOpacity: root.hasFlight ? 1.0 : 0.55

            iconComponent: Component {
              Text {
                textFormat: Text.PlainText
                text: "\udb80\udc1d"
                color: root.hasDelayAlert ? root.urgent : (root.isWifi || root.isLiveInflight ? root.accent : root.foreground)
                font.family: root.fontFamily
                font.pixelSize: Style.font.display
              }
            }

            trailingControl: Component {
              Row {
                spacing: Style.space(4)
                PanelActionButton {
                  iconText: "\uf489"
                  tooltipText: "Open full TUI in terminal"
                  foreground: root.foreground
                  fontFamily: root.fontFamily
                  onClicked: root.launchTui()
                }
                PanelActionButton {
                  iconText: "\udb81\udc50"
                  tooltipText: "Refresh now"
                  enabled: !root.loading
                  foreground: root.foreground
                  fontFamily: root.fontFamily
                  onClicked: root.triggerFetch(null)
                }
              }
            }
          }

          // Subtle 3px progress bar when airborne or inbound en route
          Rectangle {
            visible: root.hasFlight && (root.isLiveInflight || root.hasLiveInbound)
            width: parent.width
            height: 3
            radius: 1
            color: root.subtleBg

            Rectangle {
              width: Math.round(parent.width * root.progressFraction)
              height: parent.height
              radius: parent.radius
              color: root.accent
              Behavior on width { NumberAnimation { duration: Style.duration(220); easing.type: Easing.OutCubic } }
            }
          }

          PanelSeparator { foreground: root.foreground }

          // 2. Two-column monospace stat grid (matching Network panel's Ping/Receiving/IP grid)
          GridLayout {
            id: statsGrid
            visible: root.hasFlight
            width: parent.width
            columns: 2
            columnSpacing: Style.space(16)
            rowSpacing: Style.space(5)

            // Row 1: Departure | Arrival (or Altitude | Speed when airborne)
            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "Altitude" : "Departure"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry && root.data.telemetry.alt_ft !== null ? String(root.data.telemetry.alt_ft) + " ft" : "--"
                  }
                  if (!root.data.departure) return "--"
                  return root.safeStr(root.data.departure.estimated || root.data.departure.scheduled, "--") + root.formatDelay(root.data.departure.delay_minutes)
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "Speed" : "Arrival"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry && root.data.telemetry.gs_kts !== null ? String(root.data.telemetry.gs_kts) + " kts" : "--"
                  }
                  if (!root.data.arrival) return "--"
                  return root.safeStr(root.data.arrival.estimated || root.data.arrival.scheduled, "--") + root.formatDelay(root.data.arrival.delay_minutes)
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            // Row 2: Term/Rwy | Predicted (or Remaining | ETA when airborne)
            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "Remaining" : "Dep Gate"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry && root.data.telemetry.dist_remaining_nm !== null ? String(root.data.telemetry.dist_remaining_nm) + " nm" : "--"
                  }
                  return root.formatTermGate(root.data.departure)
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "ETE / ETA" : "Predicted"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry ? root.safeStr(root.data.telemetry.time_remaining || root.data.telemetry.eta_local, "--") : "--"
                  }
                  if (!root.data.arrival) return "--"
                  return root.safeStr(root.data.arrival.predicted || root.formatTermGate(root.data.arrival), "--")
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            // Row 3: Inbound / V/S | Inbound ETA / Heading
            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "Vert Rate" : "Inbound"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry && root.data.telemetry.vertical_rate_fpm !== null ? String(root.data.telemetry.vertical_rate_fpm) + " fpm" : "--"
                  }
                  if (!root.data.inbound) return "--"
                  return String(root.data.inbound.callsign || "--") + (root.data.inbound.progress_pct !== null ? " (" + String(root.data.inbound.progress_pct) + "%)" : "")
                }
                color: root.hasLiveInbound && !root.isLiveInflight ? root.accent : root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: root.isLiveInflight ? "Heading" : "Inb ETA"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data) return "--"
                  if (root.isLiveInflight) {
                    return root.data.telemetry && root.data.telemetry.track_deg !== null ? String(root.data.telemetry.track_deg) + "\u00b0 " + root.safeStr(root.data.telemetry.cardinal, "") : "--"
                  }
                  return root.data.inbound && root.data.inbound.eta_min !== null ? root.formatDuration(root.data.inbound.eta_min) : "--"
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
            }

            // Row 4: Tail | FAA NAS
            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: "Aircraft"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: {
                  if (!root.data || !root.data.aircraft) return "--"
                  if (root.data.aircraft.registration) {
                    return String(root.data.aircraft.registration) + (root.data.aircraft.type ? " \u00b7 " + String(root.data.aircraft.type) : "")
                  }
                  return root.safeStr(root.data.aircraft.model, "--")
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
                elide: Text.ElideRight
              }
            }

            RowLayout {
              Layout.fillWidth: true
              Text {
                textFormat: Text.PlainText
                text: "FAA NAS"
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: root.formatFaaSummary()
                color: root.hasDelayAlert ? root.urgent : root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.body
                elide: Text.ElideRight
              }
            }
          }

          // Airport METAR weather lines (when available)
          Column {
            visible: root.hasFlight && !!(root.data.weather && (root.data.weather.dep_summary || root.data.weather.arr_summary))
            width: parent.width
            spacing: Style.space(3)

            RowLayout {
              visible: !!(root.data && root.data.weather && root.data.weather.dep_summary)
              width: parent.width
              Text {
                textFormat: Text.PlainText
                text: (root.data && root.data.departure ? String(root.data.departure.code || "DEP") : "DEP") + " " + root.safeStr(root.data && root.data.weather ? root.data.weather.dep_cat : "", "")
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
                font.bold: true
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: root.safeStr(root.data && root.data.weather ? root.data.weather.dep_summary : "", "")
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
              }
            }

            RowLayout {
              visible: !!(root.data && root.data.weather && root.data.weather.arr_summary)
              width: parent.width
              Text {
                textFormat: Text.PlainText
                text: (root.data && root.data.arrival ? String(root.data.arrival.code || "ARR") : "ARR") + " " + root.safeStr(root.data && root.data.weather ? root.data.weather.arr_cat : "", "")
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
                font.bold: true
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: root.safeStr(root.data && root.data.weather ? root.data.weather.arr_summary : "", "")
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
              }
            }
          }

          PanelSeparator { foreground: root.foreground }

          // 3. Data Source selector (matching Network's DNS PROVIDER ButtonGroup!)
          Column {
            width: parent.width
            spacing: Style.space(8)

            RowLayout {
              width: parent.width
              PanelSectionHeader {
                text: "DATA SOURCE"
                foreground: root.foreground
                fontFamily: root.fontFamily
              }
              Item { Layout.fillWidth: true }
              Text {
                textFormat: Text.PlainText
                text: root.formatSourcesLine()
                color: root.muted
                font.family: root.fontFamily
                font.pixelSize: Style.font.caption
              }
            }

            ButtonGroup {
              width: parent.width
              focusable: false
              foreground: root.foreground
              accent: root.accent
              fontFamily: root.fontFamily
              value: root.sourceMode
              options: [
                { value: "auto", label: "Auto" },
                { value: "internet", label: "Net" },
                { value: "wifi", label: "Wi-Fi" },
                { value: "home", label: "Home" },
                { value: "local", label: "SDR" }
              ]
              onChanged: function(v) {
                root.sourceMode = v
                root.triggerFetch(null)
              }
            }
          }

          PanelSeparator { foreground: root.foreground }

          // 4. Quick Flight Switcher
          Column {
            width: parent.width
            spacing: Style.space(8)

            PanelSectionHeader {
              text: "TRACK FLIGHT"
              foreground: root.foreground
              fontFamily: root.fontFamily
            }

            RowLayout {
              width: parent.width
              spacing: Style.space(6)

              TextField {
                id: flightField
                Layout.preferredWidth: Style.space(115)
                placeholderText: "WN53"
                text: root.draftFlight
                foreground: root.foreground
                accent: root.accent
                onTextEdited: root.draftFlight = text
                onAccepted: root.submitFlight()
              }

              TextField {
                id: inboundField
                Layout.fillWidth: true
                placeholderText: "Inbound / Tail (opt)"
                text: root.draftInbound
                foreground: root.foreground
                accent: root.accent
                onTextEdited: root.draftInbound = text
                onAccepted: root.submitFlight()
              }

              Button {
                text: root.loading ? "..." : "Track"
                bordered: true
                foreground: root.foreground
                accent: root.accent
                fontFamily: root.fontFamily
                onClicked: root.submitFlight()
              }
            }
          }

          // 5. Recent Aircraft Legs (OpenSky)
          PanelSeparator {
            visible: !!(root.data && root.data.recent_legs && root.data.recent_legs.length > 0)
            foreground: root.foreground
          }

          Column {
            visible: !!(root.data && root.data.recent_legs && root.data.recent_legs.length > 0)
            width: parent.width
            spacing: Style.space(6)

            PanelSectionHeader {
              text: "AIRCRAFT LEGS \u00b7 " + (root.data && root.data.aircraft && root.data.aircraft.registration ? String(root.data.aircraft.registration) : "OPENSKY")
              foreground: root.foreground
              fontFamily: root.fontFamily
            }

            Repeater {
              model: root.data && root.data.recent_legs ? root.data.recent_legs : []

              delegate: RowLayout {
                required property var modelData
                width: column.width
                spacing: Style.space(8)

                Text {
                  textFormat: Text.PlainText
                  text: String(modelData.time_local || "")
                  color: root.muted
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.caption
                }

                Text {
                  textFormat: Text.PlainText
                  text: String(modelData.callsign || "")
                  color: modelData.is_current || modelData.is_inbound ? root.accent : root.foreground
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.body
                  font.bold: modelData.is_current || modelData.is_inbound
                }

                Text {
                  textFormat: Text.PlainText
                  text: String(modelData.dep || "???") + " \u2192 " + String(modelData.arr || "???")
                  color: root.foreground
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.body
                }

                Item { Layout.fillWidth: true }

                Text {
                  textFormat: Text.PlainText
                  text: modelData.is_current ? "LIVE" : (modelData.is_inbound ? "INBOUND" : "")
                  color: root.accent
                  font.family: root.fontFamily
                  font.pixelSize: Style.font.caption
                  font.bold: true
                }
              }
            }
          }
        }
      }
    }
  }
}
