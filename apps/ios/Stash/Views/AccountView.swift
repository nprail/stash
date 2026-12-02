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
                        NavigationLink { SharedWithMeView() } label: { Label("Shared with Me", systemImage: "person.2") }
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
    @State private var tab = 0
    // link
    @State private var days = 7
    @State private var upload = false
    @State private var password = ""
    @State private var busy = false
    @State private var link: URL?
    @State private var error: String?
    // people
    @State private var people: [Person] = []
    @State private var shares: [UserShare] = []
    @State private var who: Int?
    @State private var level = "read"
    @State private var peopleError: String?

    var body: some View {
        NavigationStack {
            Form {
                Section { HStack(spacing: 12) { Thumb(entry: entry, side: 38); Text(entry.name).lineLimit(2) } }
                Section { Picker("Share with", selection: $tab) { Text("People").tag(0); Text("Link").tag(1) }.pickerStyle(.segmented).listRowBackground(Color.clear).listRowInsets(EdgeInsets()) }
                if tab == 0 { peopleSections } else { linkSections }
            }
            .navigationTitle("Share")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
            .task { await loadPeople() }
        }
        .presentationDetents([.medium, .large])
    }

    @ViewBuilder private var peopleSections: some View {
        let available = people.filter { p in !shares.contains { $0.user.id == p.id } }
        Section {
            Picker("Person", selection: $who) { Text("Choose…").tag(Int?.none); ForEach(available) { Text($0.name).tag(Int?.some($0.id)) } }
            Picker("Access", selection: $level) { Text("Can view").tag("read"); Text("Can edit").tag("write") }
            Button { Task { await add() } } label: { HStack { Spacer(); Text("Share").bold(); Spacer() } }.disabled(who == nil || busy)
        } header: { Text("Add a person") } footer: {
            if let peopleError { Text(peopleError).foregroundStyle(Theme.danger) } else { Text("They sign in with their own account and find it under Shared with Me.") }
        }
        if !shares.isEmpty {
            Section("People with access") {
                ForEach(shares) { s in
                    HStack {
                        Text(s.user.name)
                        Spacer()
                        Menu {
                            Picker("Access", selection: Binding(get: { s.level }, set: { l in Task { await update(s, l) } })) { Text("Can view").tag("read"); Text("Can edit").tag("write") }
                            Button("Remove", role: .destructive) { Task { await remove(s) } }
                        } label: { Text(s.level == "write" ? "Can edit" : "Can view").foregroundStyle(.secondary); Image(systemName: "chevron.up.chevron.down").font(.caption).foregroundStyle(.secondary) }
                    }
                    .swipeActions { Button(role: .destructive) { Task { await remove(s) } } label: { Label("Remove", systemImage: "person.badge.minus") } }
                }
            }
        }
    }

    @ViewBuilder private var linkSections: some View {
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
            } footer: { Text(upload ? "Anyone with the link can add files to this folder, but not see what's in it." : "Anyone with the link can view \(entry.isDir ? "this folder" : "this file"), no account needed.") }
            if let error { Section { Text(error).foregroundStyle(Theme.danger) } }
            Section { Button { create() } label: { HStack { Spacer(); if busy { ProgressView() } else { Text("Create Link").bold() }; Spacer() } }.disabled(busy) }
        }
    }

    private func loadPeople() async {
        guard let api = app.api else { return }
        if let d: Directory = try? await api.get("/directory/users") { people = d.users }
        await reloadShares()
    }
    private func reloadShares() async {
        if let s: UserShares = try? await app.api?.get("/shares/users") { shares = s.byMe.filter { $0.path == entry.path } }
    }
    private func add() async {
        guard let who, let api = app.api else { return }
        busy = true; peopleError = nil; defer { busy = false }
        do { _ = try await api.raw("POST", "/shares/users", body: ["path": entry.path, "user_id": who, "level": level]); self.who = nil; await reloadShares() }
        catch { peopleError = error.localizedDescription }
    }
    private func update(_ s: UserShare, _ l: String) async {
        do { try await app.api?.send("PATCH", "/shares/users/\(s.id)", body: ["level": l]); await reloadShares() } catch { peopleError = error.localizedDescription }
    }
    private func remove(_ s: UserShare) async {
        do { try await app.api?.send("DELETE", "/shares/users/\(s.id)"); await reloadShares() } catch { peopleError = error.localizedDescription }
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

/// Everything other people on this server have shared with you, and what you have shared with them.
struct SharedWithMeView: View {
    @Environment(AppModel.self) private var app
    @State private var data: UserShares?
    @State private var error: String?
    @State private var opener = Opener()

    var body: some View {
        Group {
            if let data {
                if data.withMe.isEmpty && data.byMe.isEmpty {
                    ContentUnavailableView("Nothing shared yet", systemImage: "person.2", description: Text("When someone on this server shares a file or folder with you, it shows up here. Share your own from any item: swipe it and tap Link, then choose People."))
                } else {
                    List {
                        if !data.withMe.isEmpty {
                            Section("Shared with me") { ForEach(data.withMe) { s in row(s, who: "from \(s.owner.name)") } }
                        }
                        if !data.byMe.isEmpty {
                            Section("Shared by me") {
                                ForEach(data.byMe) { s in row(s, who: "with \(s.user.name)").swipeActions { Button(role: .destructive) { Task { await remove(s) } } label: { Label("Stop", systemImage: "person.badge.minus") } } }
                            }
                        }
                    }
                }
            } else if let error { ContentUnavailableView("Couldn't load", systemImage: "wifi.exclamationmark", description: Text(error)) }
            else { ProgressView() }
        }
        .navigationTitle("Shared with Me")
        .navigationBarTitleDisplayMode(.inline)
        .navigationDestination(for: Entry.self) { BrowserView(path: $0.path, title: $0.name) }
        .fileViewer(opener)
        .task { await load() }
        .refreshable { await load() }
    }

    @ViewBuilder private func row(_ s: UserShare, who: String) -> some View {
        let content = HStack(spacing: 12) {
            Thumb(entry: s.asEntry)
            VStack(alignment: .leading, spacing: 2) {
                Text(s.name).lineLimit(2)
                Text("\(who) · \(s.effective == "write" ? "Can edit" : "Can view")").font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
        }.contentShape(Rectangle())
        if s.isDir { NavigationLink(value: s.asEntry) { content } }
        else { Button { opener.open(s.asEntry, api: app.api) } label: { content }.buttonStyle(.plain) }
    }

    private func load() async {
        do { data = try await app.api?.get("/shares/users"); error = nil } catch is CancellationError {} catch { self.error = error.localizedDescription }
    }
    private func remove(_ s: UserShare) async { try? await app.api?.send("DELETE", "/shares/users/\(s.id)"); await load() }
}
