import AuthenticationServices
import SwiftUI

struct LoginView: View {
    @Environment(AppModel.self) private var model
    @State private var server = ""
    @State private var name = ""
    @State private var password = ""
    @State private var code = ""
    @State private var needCode = false
    @State private var passkeyOnly = false
    @State private var busy = false
    @State private var error: String?
    @FocusState private var focus: Field?
    private enum Field { case server, name, password, code }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    VStack(spacing: 14) {
                        StashLogo(size: 76)
                        VStack(spacing: 4) {
                            Text("Stash").font(.largeTitle.bold())
                            Text("Your files, on your hardware.").font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 12)
                    .listRowBackground(Color.clear)
                }
                Section {
                    LabeledContent("Server") {
                        TextField("files.example.com", text: $server)
                            .textContentType(.URL).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .multilineTextAlignment(.trailing).focused($focus, equals: .server).submitLabel(.next).onSubmit { focus = .name }
                    }
                } footer: { Text("The address you use in a browser. Include the port for a home server, like nas.local:8080.") }
                Section {
                    LabeledContent("Username") {
                        TextField("Required", text: $name).textContentType(.username).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .multilineTextAlignment(.trailing).focused($focus, equals: .name).submitLabel(.next).onSubmit { focus = .password }
                    }
                    LabeledContent("Password") {
                        SecureField("Required", text: $password).textContentType(.password)
                            .multilineTextAlignment(.trailing).focused($focus, equals: .password).submitLabel(needCode ? .next : .go).onSubmit { needCode ? (focus = .code) : submit() }
                    }
                    if needCode {
                        LabeledContent("Code") {
                            TextField("6 digits", text: $code).textContentType(.oneTimeCode).keyboardType(.numberPad)
                                .multilineTextAlignment(.trailing).focused($focus, equals: .code)
                        }
                    }
                } footer: {
                    if passkeyOnly { Text("This account asks for a passkey as its second step, which the app can't use yet. Add an authenticator app to the account on the web, then sign in here with its code.") }
                    else if needCode { Text("Enter the code from your authenticator app.") }
                }
                if let error { Section { Label(error, systemImage: "exclamationmark.triangle.fill").foregroundStyle(Theme.danger).font(.subheadline) } }
                Section {
                    Button(action: submit) {
                        HStack { Spacer(); if busy { ProgressView().tint(.white) } else { Text("Sign In").bold() }; Spacer() }
                    }
                    .brandProminent()
                    .disabled(busy || server.isEmpty || name.isEmpty || password.isEmpty)
                    .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)).listRowBackground(Color.clear)
                    Button(action: browser) {
                        HStack { Spacer(); Label("Sign in with a Passkey…", systemImage: "person.badge.key.fill"); Spacer() }
                    }
                    .buttonStyle(.bordered).tint(Theme.primary).controlSize(.large)
                    .disabled(busy || server.isEmpty)
                    .listRowInsets(EdgeInsets(top: 6, leading: 0, bottom: 6, trailing: 0)).listRowBackground(Color.clear)
                } footer: { Text("Opens your server's sign-in page in a secure sheet, where passkeys, and any other way you sign in on the web, work as usual.") }
            }
            .frame(maxWidth: 560)
            .frame(maxWidth: .infinity)
            .background(Color(.systemGroupedBackground))
            .navigationBarTitleDisplayMode(.inline)
            .onAppear {
                if let u = model.serverURL { server = u.absoluteString }
                focus = server.isEmpty ? .server : .name
            }
        }
    }

    private func browser() {
        guard !busy, !server.isEmpty else { return }
        busy = true; error = nil
        Task {
            defer { busy = false }
            do { try await model.signInWithBrowser(server: server) }
            catch let e as ASWebAuthenticationSessionError where e.code == .canceledLogin { /* closed the sheet: nothing to report */ }
            catch let e as APIError where e.code == "cancelled" {}
            catch { self.error = error.localizedDescription }
        }
    }

    private func submit() {
        guard !busy, !server.isEmpty, !name.isEmpty, !password.isEmpty else { return }
        busy = true; error = nil
        Task {
            defer { busy = false }
            do { try await model.signIn(server: server, name: name, password: password, totp: needCode ? code : nil) }
            catch let e as APIError where e.code == "totp_required" || e.code == "second_factor_required" {
                needCode = e.totp != false
                passkeyOnly = e.totp == false
                if needCode { focus = .code }
            }
            catch let e as URLError { error = e.code == .appTransportSecurityRequiresSecureConnection ? "This server needs https." : "Can't reach the server. Check the address and your connection." }
            catch { self.error = error.localizedDescription }
        }
    }
}
