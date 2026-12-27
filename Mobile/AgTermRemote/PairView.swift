import AgTermCore
import SwiftUI
import UIKit
import VisionKit

/// First run, or after the Mac removed this phone: scan the Mac's code, or paste its link.
struct PairView: View {
    @Environment(Remote.self) private var remote
    @State private var scanning = false
    @State private var problem: String?

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                Text("AGTERM REMOTE")
                    .font(Ink.label).tracking(1).foregroundStyle(Ink.fg3)
                Text("Pair your Mac")
                    .font(.system(.largeTitle, design: .serif))
                    .foregroundStyle(Ink.fg)
                Text("Watch your tabs, answer prompts and send replies from your iPhone.")
                    .font(.body)
                    .foregroundStyle(Ink.fg2)
                Hairline()
                VStack(alignment: .leading, spacing: 16) {
                    step("01", "On your Mac, open agterm Settings → Teams & Phone.")
                    step("02", "Turn on the phone switch and click Pair a Phone.")
                    step("03", "Scan the code with this iPhone or paste the pairing link.")
                }
                if let message = problem ?? remote.unpairedReason {
                    Text(message).font(.subheadline).foregroundStyle(Ink.danger)
                }
                if remote.isPairing {
                    Text("Pairing…").font(Ink.label).foregroundStyle(Ink.fg2)
                } else {
                    VStack(spacing: 12) {
                        Button { problem = nil; scanning = true } label: {
                            Label("Scan Code", systemImage: "qrcode.viewfinder").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(InkButtonStyle(kind: .accent))
                        Button(action: paste) {
                            Label("Paste Link", systemImage: "doc.on.clipboard").frame(maxWidth: .infinity)
                        }
                        .buttonStyle(InkButtonStyle())
                        Button("No Mac nearby? Try the demo") { problem = nil; remote.startDemo() }
                            .font(.subheadline)
                            .foregroundStyle(Ink.accent)
                            .frame(minHeight: 44)
                            .accessibilityIdentifier("try-demo")
                    }
                }
                Hairline()
                VStack(alignment: .leading, spacing: 0) {
                    Text("Connects through the agmux relay over TLS. Keep agterm running on your Mac.")
                        .font(.footnote).foregroundStyle(Ink.fg3)
                    Link("Privacy Policy", destination: privacyPolicyURL)
                        .font(.footnote).foregroundStyle(Ink.fg2).frame(minHeight: 44)
                }
            }
            .padding(24)
        }
        .background(Ink.bg)
        .sheet(isPresented: $scanning) {
            ScannerSheet { link in
                scanning = false
                remote.pair(link)
            }
        }
    }

    private func step(_ number: String, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text(number).font(Ink.mono(13, .medium)).foregroundStyle(Ink.accent)
            Text(text).font(.body).foregroundStyle(Ink.fg)
        }
    }

    private func paste() {
        guard let text = UIPasteboard.general.string?.trimmingCharacters(in: .whitespacesAndNewlines),
              let url = URL(string: text), let link = PairLink(url: url) else {
            problem = "The clipboard doesn't hold a pairing link. Copy it from agterm Settings on your Mac."
            return
        }
        problem = nil
        remote.pair(link)
    }
}

/// Full-screen camera that closes on the first agterm (or agmux) pairing code it sees.
private struct ScannerSheet: View {
    let found: (PairLink) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Group {
                if DataScannerViewController.isSupported, DataScannerViewController.isAvailable {
                    Scanner(found: found).ignoresSafeArea()
                } else {
                    Text("This iPhone can't scan here. Point the Camera app at the code instead, or copy the link on the Mac and use Paste Link.")
                        .font(.system(size: 15))
                        .foregroundStyle(Ink.fg2)
                        .padding(24)
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                        .background(Ink.bg)
                }
            }
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
            }
            .navigationTitle("Scan Pairing Code")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}

private struct Scanner: UIViewControllerRepresentable {
    let found: (PairLink) -> Void

    func makeUIViewController(context: Context) -> DataScannerViewController {
        let scanner = DataScannerViewController(recognizedDataTypes: [.barcode(symbologies: [.qr])],
                                                qualityLevel: .balanced, isHighlightingEnabled: true)
        scanner.delegate = context.coordinator
        try? scanner.startScanning()
        return scanner
    }

    func updateUIViewController(_ controller: DataScannerViewController, context: Context) {}

    static func dismantleUIViewController(_ controller: DataScannerViewController, coordinator: Coordinator) {
        controller.stopScanning()
    }

    func makeCoordinator() -> Coordinator { Coordinator(found: found) }

    final class Coordinator: NSObject, DataScannerViewControllerDelegate {
        let found: (PairLink) -> Void
        private var done = false

        init(found: @escaping (PairLink) -> Void) { self.found = found }

        func dataScanner(_ scanner: DataScannerViewController, didAdd items: [RecognizedItem], allItems: [RecognizedItem]) {
            for case .barcode(let code) in items {
                guard !done, let text = code.payloadStringValue, let url = URL(string: text),
                      let link = PairLink(url: url) else { continue }
                done = true
                found(link)
            }
        }
    }
}
