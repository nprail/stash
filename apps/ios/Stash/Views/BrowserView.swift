import PhotosUI
import QuickLook
import SwiftUI
import UniformTypeIdentifiers

@Observable @MainActor
final class BrowserModel {
    let path: String
    var items: [Entry] = []
    var cursor: String?
    var access = "read"
    var loading = false
    var loaded = false
    var error: String?
    var sort: String { didSet { UserDefaults.standard.set(sort, forKey: "sort") } }
    var ascending: Bool { didSet { UserDefaults.standard.set(ascending, forKey: "asc") } }
    var canWrite: Bool { access == "write" }

    init(path: String) {
        self.path = path
        sort = UserDefaults.standard.string(forKey: "sort") ?? "name"
        ascending = UserDefaults.standard.object(forKey: "asc") as? Bool ?? true
    }

    func load(api: API?, more: Bool = false) async {
        guard let api, !loading else { return }
        if more && cursor == nil { return }
        loading = true; defer { loading = false }
        do {
            let l = try await api.list(path, sort: sort, order: ascending ? "asc" : "desc", cursor: more ? cursor : nil)
            items = more ? items + l.items : l.items
            cursor = l.nextCursor; access = l.access; error = nil; loaded = true
        } catch is CancellationError {} catch { self.error = error.localizedDescription }
    }

    func child(_ name: String) -> String { path == "/" ? "/" + name : path + "/" + name }
}

struct BrowserView: View {
    @Environment(AppModel.self) private var app
    let path: String
    let title: String
    @State private var vm: BrowserModel
    @State private var opener = Opener()
    @State private var photos: [PhotosPickerItem] = []
    @State private var pickingPhotos = false
    @State private var pickingFiles = false
    @State private var newFolder = false
    @State private var newDocExt: String?
    @State private var newDocName = ""
    @State private var folderName = ""
    @State private var renaming: Entry?
    @State private var renameTo = ""
    @State private var deleting: Entry?
    @State private var moving: Entry?
    @State private var sharing: Entry?
    @State private var shareFile: URL?
    @State private var uploading: (done: Int, total: Int)?
    @State private var message: String?
    @Environment(\.horizontalSizeClass) private var sizeClass
    /// "auto" = grid on iPad, list on iPhone; the toolbar toggle makes it explicit.
    @AppStorage("viewMode") private var viewMode = "auto"
    private var showGrid: Bool { viewMode == "grid" || (viewMode == "auto" && sizeClass == .regular) }

    init(path: String, title: String) {
        self.path = path; self.title = title
        _vm = State(initialValue: BrowserModel(path: path))
    }

    var body: some View {
        Group {
            if !vm.loaded && vm.loading { ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity) }
            else if let e = vm.error, vm.items.isEmpty {
                ContentUnavailableView { Label("Couldn't load", systemImage: "wifi.exclamationmark") } description: { Text(e) } actions: { Button("Try Again") { Task { await vm.load(api: app.api) } }.buttonStyle(.bordered) }
            } else if vm.items.isEmpty && vm.loaded {
                ContentUnavailableView { Label("Empty folder", systemImage: "folder") } description: { Text(vm.canWrite ? "Add files with the + button." : "Nothing here yet.") }
            } else if showGrid { grid } else { list }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(path == "/" ? .large : .inline)
        .toolbar { toolbar }
        .task { if !vm.loaded { await vm.load(api: app.api) } }
        .refreshable { await vm.load(api: app.api) }
        .onChange(of: vm.sort) { Task { await vm.load(api: app.api) } }
        .onChange(of: vm.ascending) { Task { await vm.load(api: app.api) } }
        .fileViewer(opener)
        .photosPicker(isPresented: $pickingPhotos, selection: $photos, matching: .any(of: [.images, .videos]))
        .onChange(of: photos) { _, new in if !new.isEmpty { Task { await uploadPhotos(new) } } }
        .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { r in
            if case .success(let urls) = r { Task { await uploadFiles(urls) } }
        }
        .alert("New Folder", isPresented: $newFolder) {
            TextField("Name", text: $folderName).textInputAutocapitalization(.words)
            Button("Cancel", role: .cancel) {}
            Button("Create") { Task { await run("Couldn't create the folder") { try await app.api?.send("POST", "/files/mkdir", body: ["path": vm.child(folderName.trimmingCharacters(in: .whitespaces))]) } } }
        }
        .alert("New Document", isPresented: Binding(get: { newDocExt != nil }, set: { if !$0 { newDocExt = nil } })) {
            TextField("Name", text: $newDocName).textInputAutocapitalization(.words)
            Button("Cancel", role: .cancel) {}
            Button("Create") { let ext = newDocExt, name = newDocName; Task { await createDocument(ext: ext, name: name) } }
        } message: { Text("Saved as .\(newDocExt ?? "")") }
        .alert("Rename", isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField("Name", text: $renameTo).textInputAutocapitalization(.never)
            Button("Cancel", role: .cancel) {}
            Button("Rename") { if let e = renaming { Task { await run("Couldn't rename") { try await app.api?.send("POST", "/files/rename", body: ["path": e.path, "name": renameTo]) } } } }
        }
        .confirmationDialog("Move “\(deleting?.name ?? "")” to the trash?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }), titleVisibility: .visible) {
            Button("Move to Trash", role: .destructive) { if let e = deleting { Task { await run("Couldn't delete") { try await app.api?.send("POST", "/files/delete", body: ["paths": [e.path]]) } } } }
        } message: { Text("You can restore it from Trash for a while.") }
        .sheet(item: $moving) { e in FolderPicker(moving: e) { dest in await run("Couldn't move") { try await app.api?.send("POST", "/files/move", body: ["paths": [e.path], "dest": dest]) } } }
        .sheet(item: $sharing) { e in ShareLinkSheet(entry: e) }
        .sheet(isPresented: Binding(get: { shareFile != nil }, set: { if !$0 { shareFile = nil } })) { if let u = shareFile { ShareSheet(items: [u]).presentationDetents([.medium, .large]) } }
        .overlay(alignment: .bottom) {
            if let u = uploading { Banner(text: "Uploading \(min(u.done + 1, u.total)) of \(u.total)…", systemImage: "arrow.up.circle.fill") }
            else if let b = opener.busy { Banner(text: "Preparing \(b)…", systemImage: "arrow.down.circle.fill") }
            else if let m = message ?? opener.error { Banner(text: m, systemImage: "exclamationmark.triangle.fill", tint: Theme.danger).onTapGesture { message = nil; opener.error = nil } }
        }
        .animation(.smooth, value: uploading?.done)
    }

    private var list: some View {
        List {
            ForEach(vm.items) { e in
                Group {
                    if e.isDir {
                        NavigationLink(value: e) { EntryRow(entry: e) }
                    } else {
                        Button { opener.open(e, api: app.api) } label: { EntryRow(entry: e) }.buttonStyle(.plain)
                    }
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    if e.canWrite && path != "/" { Button { deleting = e } label: { Label("Delete", systemImage: "trash") }.tint(.red) }
                    Button { sharing = e } label: { Label("Link", systemImage: "link") }.tint(Theme.primary)
                }
                .contextMenu { menu(for: e) }
                .onAppear { if e.id == vm.items.last?.id { Task { await vm.load(api: app.api, more: true) } } }
            }
            if vm.cursor != nil { HStack { Spacer(); ProgressView(); Spacer() }.listRowSeparator(.hidden) }
        }
        .listStyle(.plain)
    }

    private var grid: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150, maximum: 220), spacing: 16, alignment: .top)], spacing: 20) {
                ForEach(vm.items) { e in
                    Group {
                        if e.isDir { NavigationLink(value: e) { GridCell(entry: e) } }
                        else { Button { opener.open(e, api: app.api) } label: { GridCell(entry: e) } }
                    }
                    .buttonStyle(.plain)
                    .contextMenu { menu(for: e) }
                    .onAppear { if e.id == vm.items.last?.id { Task { await vm.load(api: app.api, more: true) } } }
                }
            }
            .padding(20)
            if vm.cursor != nil { ProgressView().padding() }
        }
    }

    @ViewBuilder private func menu(for e: Entry) -> some View {
        if !e.isDir {
            Button { opener.open(e, api: app.api) } label: { Label("Open", systemImage: "eye") }
            if e.isEditable && e.canWrite { Button { opener.edit(e) } label: { Label("Edit", systemImage: "square.and.pencil") } }
            Button { Task { await shareDownloaded(e) } } label: { Label("Share File…", systemImage: "square.and.arrow.up") }
        }
        Button { sharing = e } label: { Label("Create Share Link…", systemImage: "link") }
        if e.canWrite && path != "/" {
            Divider()
            Button { renameTo = e.name; renaming = e } label: { Label("Rename", systemImage: "pencil") }
            Button { moving = e } label: { Label("Move…", systemImage: "folder") }
            Button(role: .destructive) { deleting = e } label: { Label("Move to Trash", systemImage: "trash") }
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button { viewMode = showGrid ? "list" : "grid" } label: { Image(systemName: showGrid ? "list.bullet" : "square.grid.2x2") }
                .accessibilityLabel(showGrid ? "Show as list" : "Show as grid")
        }
        if path != "/" { ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Picker("Sort by", selection: $vm.sort) { Text("Name").tag("name"); Text("Date Modified").tag("mtime"); Text("Size").tag("size") }
                Picker("Order", selection: $vm.ascending) { Label("Ascending", systemImage: "arrow.up").tag(true); Label("Descending", systemImage: "arrow.down").tag(false) }
            } label: { Image(systemName: "arrow.up.arrow.down") }
        } }
        if vm.canWrite && path != "/" {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { folderName = ""; newFolder = true } label: { Label("New Folder", systemImage: "folder.badge.plus") }.keyboardShortcut("n", modifiers: [.command, .shift])
                    Menu {
                        Button { newDocName = "Untitled"; newDocExt = "docx" } label: { Label("Word Document (.docx)", systemImage: "doc.richtext") }
                        Button { newDocName = "Untitled"; newDocExt = "md" } label: { Label("Markdown (.md)", systemImage: "number.square") }
                        Button { newDocName = "Untitled"; newDocExt = "txt" } label: { Label("Plain Text (.txt)", systemImage: "doc.plaintext") }
                    } label: { Label("New Document", systemImage: "doc.badge.plus") }
                    Button { pickingPhotos = true } label: { Label("Upload Photos or Videos", systemImage: "photo.on.rectangle") }
                    Button { pickingFiles = true } label: { Label("Upload Files", systemImage: "doc.badge.plus") }.keyboardShortcut("u", modifiers: .command)
                } label: { Image(systemName: "plus") }
            }
        }
    }

    // MARK: actions

    private func run(_ failure: String, _ op: () async throws -> Void) async {
        do { try await op(); await vm.load(api: app.api) }
        catch { message = "\(failure): \(error.localizedDescription)"; try? await Task.sleep(for: .seconds(4)); message = nil }
    }

    private func createDocument(ext: String?, name rawName: String) async {
        guard let ext, let api = app.api else { return }
        var name = rawName.trimmingCharacters(in: .whitespaces)
        if name.isEmpty { return }
        if !name.lowercased().hasSuffix(".\(ext)") { name += ".\(ext)" }
        let path = vm.child(name)
        do {
            try await api.send("POST", "/docs/new", body: ["path": path])
            await vm.load(api: api)
            opener.edit(Entry(id: -1, name: name, path: path, isDir: false, size: 0, mtime: Int64(Date().timeIntervalSince1970), mime: nil, ext: ext, access: "write"))
        } catch { message = "Couldn't create the document: \(error.localizedDescription)"; try? await Task.sleep(for: .seconds(4)); message = nil }
    }

    private func shareDownloaded(_ e: Entry) async {
        guard let api = app.api else { return }
        opener.busy = e.name
        defer { opener.busy = nil }
        do { shareFile = try await api.download(e) } catch { message = error.localizedDescription }
    }

    private func uploadPhotos(_ items: [PhotosPickerItem]) async {
        photos = []
        var files: [(URL, String)] = []
        let df = DateFormatter(); df.locale = Locale(identifier: "en_US_POSIX"); df.dateFormat = "yyyyMMdd-HHmmss"
        let stamp = df.string(from: Date())
        for (i, item) in items.enumerated() {
            if let f = try? await item.loadTransferable(type: PickedFile.self) {
                let ext = item.supportedContentTypes.first?.preferredFilenameExtension ?? f.url.pathExtension
                files.append((f.url, "\(item.supportedContentTypes.first?.conforms(to: .movie) == true ? "Video" : "Photo") \(stamp)\(items.count > 1 ? "-\(i + 1)" : "").\(ext)"))
            }
        }
        await upload(files)
    }

    private func uploadFiles(_ urls: [URL]) async {
        var files: [(URL, String)] = []
        for u in urls {
            let got = u.startAccessingSecurityScopedResource()
            let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
            let dest = tmp.appendingPathComponent(u.lastPathComponent)
            if (try? FileManager.default.copyItem(at: u, to: dest)) != nil { files.append((dest, u.lastPathComponent)) }
            if got { u.stopAccessingSecurityScopedResource() }
        }
        await upload(files)
    }

    private func upload(_ files: [(URL, String)]) async {
        guard let api = app.api, !files.isEmpty else { return }
        uploading = (0, files.count)
        var failed = 0
        for (i, f) in files.enumerated() {
            uploading = (i, files.count)
            do { try await api.upload(file: f.0, to: vm.child(f.1)) } catch { failed += 1; message = "Couldn't upload \(f.1): \(error.localizedDescription)" }
            try? FileManager.default.removeItem(at: f.0.deletingLastPathComponent())
        }
        uploading = nil
        await vm.load(api: app.api)
        if failed == 0 { message = files.count == 1 ? "Uploaded" : "Uploaded \(files.count) files" }
        try? await Task.sleep(for: .seconds(3)); message = nil
    }
}

struct GridCell: View {
    let entry: Entry
    var body: some View {
        VStack(spacing: 8) {
            Thumb(entry: entry, side: 128)
            Text(entry.name).font(.footnote.weight(.medium)).lineLimit(2).multilineTextAlignment(.center)
            Text(Fmt.subtitle(entry)).font(.caption2).foregroundStyle(.secondary).lineLimit(1)
        }
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .hoverEffect()
    }
}

/// Copies a picked photo/video into a temp file we own (the picker's copy disappears).
struct PickedFile: Transferable {
    let url: URL
    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .item) { received in
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let dest = dir.appendingPathComponent(received.file.lastPathComponent)
            try FileManager.default.copyItem(at: received.file, to: dest)
            return PickedFile(url: dest)
        }
    }
}

/// Browse folders only, to choose where something moves to.
struct FolderPicker: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let moving: Entry
    let onPick: (String) async -> Void
    @State private var stack: [String] = ["/"]
    @State private var items: [Entry] = []
    @State private var canWrite = false
    @State private var loading = true

    private var current: String { stack.last! }

    var body: some View {
        NavigationStack {
            List {
                if stack.count > 1 {
                    Button { stack.removeLast() } label: { Label("Back", systemImage: "chevron.left") }
                }
                ForEach(items.filter { $0.isDir && $0.path != moving.path }) { f in
                    Button { stack.append(f.path) } label: { HStack { Thumb(entry: f, side: 32); Text(f.name); Spacer(); Image(systemName: "chevron.right").font(.footnote).foregroundStyle(.tertiary) } }.buttonStyle(.plain)
                }
                if !loading && items.filter(\.isDir).isEmpty { Text("No subfolders").foregroundStyle(.secondary) }
            }
            .overlay { if loading { ProgressView() } }
            .navigationTitle(current == "/" ? "Move to…" : (current as NSString).lastPathComponent)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Move Here") { Task { await onPick(current); dismiss() } }.disabled(current == "/" || !canWrite) }
            }
            .task(id: current) {
                loading = true
                if let l = try? await app.api?.list(current, sort: "name", order: "asc") { items = l.items; canWrite = l.canWrite } else { items = [] }
                loading = false
            }
        }
    }
}
