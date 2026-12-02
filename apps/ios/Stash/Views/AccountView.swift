import SwiftUI

struct AccountView: View {
    @Environment(AppModel.self) private var app
    /// Shared links and trash are sidebar entries on iPad, so only show them here on iPhone.
    var showLibrary = true
    @State private var confirmSignOut = false

    var body: some View {
        NavigationStack {
            List {
                Section {
                    HStack(spacing: 14) {
                        ZStack { Circle().fill(Theme.primarySoft); Text(String((app.me?.user.name ?? "?").prefix(1)).uppercased()).font(.title2.bold()).foregroundStyle(Theme.primaryInk) }.frame(width: 54, height: 54)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(app.me?.user.name ?? "").font(.headline)
                            Text((app.me?.user.role ?? "").capitalized).font(.subheadline).foregroundStyle(.secondary)
                        }
                    }.padding(.vertical, 4)
                    LabeledContent("Server", value: app.serverURL?.host(percentEncoded: false) ?? "")
                    if let me = app.me?.user { LabeledContent("Two-factor", value: me.totpEnabled ? "On" : "Off") }
                }
                if showLibrary {
                    Section {
                        NavigationLink { SharesView() } label: { Label("Shared Links", systemImage: "link") }
                        NavigationLink { TrashView() } label: { Label("Trash", systemImage: "trash") }
                    }
                }
                Section {
                    Button(role: .destructive) { confirmSignOut = true } label: { Label("Sign Out", systemImage: "rectangle.portrait.and.arrow.right") }
                } footer: {
                    VStack(spacing: 6) {
                        StashLogo(size: 30)
                        Text("Stash \(Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "")").font(.footnote)
                    }.frame(maxWidth: .infinity).padding(.top, 24)
                }
            }
            .frame(maxWidth: 640)
            .frame(maxWidth: .infinity)
            .background(Color(.systemGroupedBackground))
            .navigationTitle("Account")
            .confirmationDialog("Sign out of Stash on this iPhone?", isPresented: $confirmSignOut, titleVisibility: .visible) {
                Button("Sign Out", role: .destructive) { Task { await app.signOut() } }
            }
        }
    }
}

struct SharesView: View {
    @Environment(AppModel.self) private var app
    @State private var items: [ShareItem] = []
    @State private var loaded = false
    @State private var error: String?

    var body: some View {
        Group {
            if !loaded && error == nil { ProgressView() }
            else if items.isEmpty { ContentUnavailableView(error == nil ? "No shared links" : "Couldn't load", systemImage: "link", description: Text(error ?? "Create one from any file or folder: swipe it and tap Link.")) }
            else {
                List {
                    ForEach(items) { s in
                        VStack(alignment: .leading, spacing: 4) {
                            Text(((s.path ?? "") as NSString).lastPathComponent.isEmpty ? (s.path ?? "") : ((s.path ?? "") as NSString).lastPathComponent).font(.body)
                            Text(detail(s)).font(.footnote).foregroundStyle(.secondary)
                        }
                        .contextMenu {
                            if let u = url(s) { ShareLink(item: u) { Label("Share Link", systemImage: "square.and.arrow.up") }; Button { UIPasteboard.general.url = u } label: { Label("Copy Link", systemImage: "doc.on.doc") } }
                        }
                        .swipeActions { Button(role: .destructive) { Task { await revoke(s) } } label: { Label("Revoke", systemImage: "xmark.circle") } }
                    }
                }
            }
        }
        .navigationTitle("Shared Links")
        .navigationBarTitleDisplayMode(.inline)
        .task { await load() }
        .refreshable { await load() }
    }

    private func url(_ s: ShareItem) -> URL? { app.serverURL?.appendingPathComponent("s/\(s.token)") }
    private func detail(_ s: ShareItem) -> String {
        var parts = [s.mode == "upload" ? "Upload-only" : "View"]
        if let e = s.expiresAt { parts.append("expires " + Date(timeIntervalSince1970: TimeInterval(e)).formatted(date: .abbreviated, time: .omitted)) } else { parts.append("no expiry") }
        if let v = s.views { parts.append("\(v) view\(v == 1 ? "" : "s")") }
        return parts.joined(separator: " · ")
    }
    private func load() async {
        do { let r: ShareList = try await app.api!.get("/shares"); items = r.items; error = nil } catch is CancellationError {} catch { self.error = error.localizedDescription }
        loaded = true
    }
    private func revoke(_ s: ShareItem) async {
        try? await app.api?.send("DELETE", "/shares/\(s.id)")
        await load()
    }
}

struct TrashView: View {
    @Environment(AppModel.self) private var app
    @State private var items: [TrashItem] = []
    @State private var retention: Int?
    @State private var loaded = false
    @State private var error: String?
    @State private var confirmEmpty = false

    var body: some View {
        Group {
            if !loaded && error == nil { ProgressView() }
            else if items.isEmpty { ContentUnavailableView(error == nil ? "Trash is empty" : "Couldn't load", systemImage: "trash", description: Text(error ?? "Deleted files wait here before they're gone for good.")) }
            else {
                List {
                    Section { ForEach(items) { t in
                        HStack(spacing: 12) {
                            Image(systemName: t.isDir ? "folder.fill" : "doc.fill").foregroundStyle(t.isDir ? Theme.primary : .secondary).frame(width: 32)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(t.name).lineLimit(2)
                                Text(((t.originalPath as NSString).deletingLastPathComponent) + " · deleted " + Date(timeIntervalSince1970: TimeInterval(t.trashedAt)).formatted(.relative(presentation: .named))).font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                            }
                        }
                        .swipeActions(edge: .leading) { Button { Task { await restore(t) } } label: { Label("Restore", systemImage: "arrow.uturn.backward") }.tint(Theme.primary) }
                        .swipeActions(edge: .trailing) { Button(role: .destructive) { Task { await remove(t) } } label: { Label("Delete", systemImage: "trash") } }
                    } } footer: { if let r = retention { Text("Items are deleted for good after \(r) days. Swipe right to restore.") } }
                }
            }
        }
        .navigationTitle("Trash")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { if !items.isEmpty { ToolbarItem(placement: .topBarTrailing) { Button("Empty", role: .destructive) { confirmEmpty = true } } } }
        .confirmationDialog("Permanently delete everything in the trash?", isPresented: $confirmEmpty, titleVisibility: .visible) {
            Button("Empty Trash", role: .destructive) { Task { try? await app.api?.send("POST", "/trash/empty"); await load() } }
        } message: { Text("This can't be undone.") }
        .task { await load() }
        .refreshable { await load() }
    }

    private func load() async {
        do { let r: TrashResponse = try await app.api!.get("/trash"); items = r.items; retention = r.retentionDays; error = nil } catch is CancellationError {} catch { self.error = error.localizedDescription }
        loaded = true
    }
    private func restore(_ t: TrashItem) async { try? await app.api?.send("POST", "/trash/restore", body: ["ids": [t.id]]); await load() }
    private func remove(_ t: TrashItem) async { try? await app.api?.send("DELETE", "/trash/\(t.id)"); await load() }
}

struct ShareLinkSheet: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let entry: Entry
    @State private var days = 7
    @State private var upload = false
    @State private var password = ""
    @State private var busy = false
    @State private var link: URL?
    @State private var error: String?

    var body: some View {
        NavigationStack {
            Form {
                Section { HStack(spacing: 12) { Thumb(entry: entry, side: 38); Text(entry.name).lineLimit(2) } }
                if let link {
                    Section("Link ready") {
                        Text(link.absoluteString).font(.callout.monospaced()).textSelection(.enabled)
                        ShareLink(item: link) { Label("Share…", systemImage: "square.and.arrow.up") }
                        Button { UIPasteboard.general.url = link } label: { Label("Copy Link", systemImage: "doc.on.doc") }
                    }
                } else {
                    Section {
                        Picker("Expires", selection: $days) { Text("In 1 day").tag(1); Text("In 7 days").tag(7); Text("In 30 days").tag(30); Text("Never").tag(0) }
                        if entry.isDir && entry.canWrite { Toggle("Let people upload here", isOn: $upload) }
                        SecureField("Password (optional)", text: $password).textContentType(.newPassword)
                    } footer: { Text(upload ? "Anyone with the link can add files to this folder, but not see what's in it." : "Anyone with the link can view \(entry.isDir ? "this folder" : "this file").") }
                    if let error { Section { Text(error).foregroundStyle(Theme.danger) } }
                    Section { Button { create() } label: { HStack { Spacer(); if busy { ProgressView() } else { Text("Create Link").bold() }; Spacer() } }.disabled(busy) }
                }
            }
            .navigationTitle("Share")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }

    private func create() {
        busy = true; error = nil
        Task {
            defer { busy = false }
            var body: [String: Any] = ["path": entry.path, "mode": upload ? "upload" : "view"]
            if days > 0 { body["expires_in_days"] = days }
            if !password.isEmpty { body["password"] = password }
            do {
                let r: NewShareResponse = try await app.api!.post("/shares", body: body)
                link = app.serverURL?.appendingPathComponent("s/\(r.token)")
            } catch { self.error = error.localizedDescription }
        }
    }
}
