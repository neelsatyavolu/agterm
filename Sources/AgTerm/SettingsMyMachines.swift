import SwiftUI

/// My machines: agents on this Mac and on the user's other computers signed in to the same agterm
/// Teams account reach each other through consult (docs/my-machines.md).
struct MyMachinesSection: View {
    @ObservedObject var account: TeamsAccount
    @ObservedObject var machines: MyMachines

    var body: some View {
        if account.isSignedIn {
            Section {
                Toggle("Connect my other machines", isOn: Binding(get: { machines.enabled }, set: { machines.setEnabled($0) }))
            } header: {
                Text("My Machines")
            } footer: {
                Text("""
                    Agents on this Mac and on your other Macs and Windows PCs signed in to this account see each \
                    other's agent tabs (title, folder name, branch, status) in consult's list_sessions. They can ask \
                    a read-only copy of one a question, which runs on the computer that has the tab, and send it a \
                    message, typed into the agent as its next prompt. The computers also appear in the menu at the \
                    top left, to open their tabs once you click Allow on them. No team is needed.
                    """)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.leading)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}
