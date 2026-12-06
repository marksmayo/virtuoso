import SwiftUI

// What the iOS device tests drive: a form, a long list and a deep link, the surfaces the
// Android tests find in Settings and the bench apps.
@main
struct FixtureApp: App {
    @State private var link = ""

    var body: some Scene {
        WindowGroup {
            NavigationStack {
                List {
                    NavigationLink("Form") { FormScreen() }
                    NavigationLink("Long list") { LongList() }
                    NavigationLink("Location") { LocationScreen() }
                    NavigationLink("Counter") { CounterScreen() }
                    NavigationLink("Loading") { LoadingScreen() }
                    NavigationLink("Wizard") { KeyboardScreen(closesOnTouch: true) }
                    NavigationLink("Stubborn") { KeyboardScreen(closesOnTouch: false) }
                    NavigationLink("Middle") { MiddleButtonScreen(closesOnTouch: false) }
                    NavigationLink("Middle touch") { MiddleButtonScreen(closesOnTouch: true) }
                    NavigationLink("Drawn") { DrawnScreen() }
                    NavigationLink("Merged") { MergedScreen() }
                    NavigationLink("Confetti") { ConfettiScreen() }
                    NavigationLink("Scroll touch") { ScrollTouchScreen() }
                    AppearanceText()
                    if !link.isEmpty { Text("Opened \(link)") }
                    // A launch argument `-greeting X` is a user default, as on any iOS app.
                    if let g = UserDefaults.standard.string(forKey: "greeting") { Text("Greeting: \(g)") }
                }
                .navigationTitle("Fixture")
            }
            .onOpenURL { link = $0.absoluteString }
        }
    }
}

/// The appearance the app draws in: it redraws when the simulator's changes.
struct AppearanceText: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        Text("Appearance: \(scheme == .dark ? "dark" : "light")")
    }
}

struct FormScreen: View {
    @State private var name = ""
    @State private var secret = ""
    @State private var subscribed = false
    @State private var greeting = ""

    var body: some View {
        Form {
            TextField("Name", text: $name).accessibilityIdentifier("name-field")
            SecureField("Password", text: $secret).accessibilityIdentifier("password-field")
            Toggle("Subscribe", isOn: $subscribed).accessibilityIdentifier("subscribe-toggle")
            Button("Submit") { greeting = "Hello, \(name)" }.accessibilityIdentifier("submit-button")
            if !greeting.isEmpty { Text(greeting).accessibilityIdentifier("greeting") }
            Text("Name length: \(name.count)")
        }
        .navigationTitle("Form")
    }
}

/// A number that changes on every frame, forever: a screen that never holds still.
struct CounterScreen: View {
    @State private var frame = 0
    private let tick = Timer.publish(every: 1.0 / 60, on: .main, in: .common).autoconnect()

    var body: some View {
        VStack(spacing: 16) {
            Text("Frame \(frame)").accessibilityIdentifier("frame-counter")
            Text("Still text")
        }
        .onReceive(tick) { _ in frame += 1 }
        .navigationTitle("Counter")
    }
}

/// A screen that says it started at once, then keeps loading rows for two seconds: a settle
/// held until it goes quiet waits the rows out; one for "Started" need not.
struct LoadingScreen: View {
    @State private var started = false
    @State private var rows: [Int] = []

    var body: some View {
        List {
            Button("Start") {
                started = true
                Task { @MainActor in
                    for i in 1...14 {
                        try? await Task.sleep(nanoseconds: 150_000_000)
                        rows.append(i)
                    }
                }
            }
            if started { Text("Started") }
            ForEach(rows, id: \.self) { Text("Loaded \($0)") }
        }
        .navigationTitle("Loading")
    }
}

/// An email field as React Native's signup wizards have it: no Done key, Return adds a line
/// and leaves the keyboard up, a drag does not close it. With `closesOnTouch`, a touch beside
/// the field that barely moves closes it (React Native's keyboardShouldPersistTaps="never");
/// without, nothing does.
struct KeyboardScreen: View {
    let closesOnTouch: Bool
    @State private var email = ""
    @FocusState private var focused: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                TextField("Email", text: $email, axis: .vertical)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($focused)
                    // Each screen's field its own id: hideKeyboard remembers per field what
                    // closed its keyboard, and that nothing does.
                    .accessibilityIdentifier(closesOnTouch ? "wizard-email" : "stubborn-email")
                Color.clear
                    .frame(height: 600)
                    .contentShape(Rectangle())
                    .gesture(DragGesture(minimumDistance: 0).onEnded { v in
                        if closesOnTouch && abs(v.translation.width) < 40 && abs(v.translation.height) < 40 { focused = false }
                    })
            }
            .padding(24)
        }
        .scrollDismissesKeyboard(.never)
        .navigationTitle(closesOnTouch ? "Wizard" : "Stubborn")
    }
}

/// A field at the top of a long scroll view, under a line that says whether the keyboard is up
/// (speedrun's Inputs screen: keyboardDismissMode on-drag, keyboardShouldPersistTaps handled):
/// a drag of the view or a tap beside the field closes the keyboard. A bar over the keyboard
/// that does not scroll takes the drag from just above it, and Return submits: only a touch
/// beside closes it, and one that scrolls the view moves the top line.
struct ScrollTouchScreen: View {
    @State private var text = ""
    @State private var submitted = 0
    @FocusState private var focused: Bool

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                Text("Keyboard: \(focused ? "shown" : "hidden")").accessibilityIdentifier("scroll-touch-state")
                TextField("Scroll touch field", text: $text)
                    .onSubmit { submitted += 1 }
                    .focused($focused)
                    .accessibilityIdentifier("scroll-touch-field")
                Text("Submitted \(submitted)")
                // Beside the field: a tap here closes the keyboard (a tap does not keep the view
                // from scrolling, as a drag gesture would).
                Color.clear
                    .frame(height: 1600)
                    .contentShape(Rectangle())
                    .onTapGesture { focused = false }
            }
            .padding(24)
        }
        .scrollDismissesKeyboard(.immediately)
        .safeAreaInset(edge: .bottom) {
            Color.gray.opacity(0.3).frame(height: 60)
        }
        .navigationTitle("Scroll touch")
    }
}

/// A field over a button that fills the screen's middle: a touch there to close the keyboard
/// would press it (the count says). Its keyboard closes with a drag, or with `closesOnTouch` only
/// with a touch beside the field that barely moves (React Native's default): that screen does not
/// scroll, and a drag and Return leave the keyboard up.
struct MiddleButtonScreen: View {
    let closesOnTouch: Bool
    @State private var text = ""
    @State private var pressed = 0
    @State private var submitted = 0
    @FocusState private var focused: Bool

    private var content: some View {
        VStack(spacing: 16) {
            Group {
                // Touch: one line, and Return submits (as a React Native field's onSubmitEditing).
                if closesOnTouch {
                    TextField("Middle field", text: $text).onSubmit { submitted += 1 }
                } else {
                    TextField("Middle field", text: $text, axis: .vertical)
                }
            }
            .focused($focused)
            .accessibilityIdentifier("middle-field")
            Text("Pressed \(pressed)")
            if closesOnTouch { Text("Submitted \(submitted)") }
            if closesOnTouch {
                // As a React Native Pressable with no role: a view that takes taps, an Other with an
                // id in the accessibility tree, not a Button.
                Text("Middle button")
                    .frame(maxWidth: .infinity, minHeight: 260)
                    .background(Color.gray.opacity(0.2))
                    .contentShape(Rectangle())
                    .onTapGesture { pressed += 1 }
                    .accessibilityElement(children: .ignore)
                    .accessibilityIdentifier("middle-button")
            } else {
                Button { pressed += 1 } label: {
                    Text("Middle button").frame(maxWidth: .infinity, minHeight: 420)
                }
                .buttonStyle(.bordered)
                .accessibilityIdentifier("middle-button")
            }
            if closesOnTouch { Spacer() }
        }
        .padding(24)
    }

    var body: some View {
        Group {
            if closesOnTouch {
                content
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(
                        Color.clear
                            .contentShape(Rectangle())
                            .gesture(DragGesture(minimumDistance: 0).onEnded { v in
                                if abs(v.translation.width) < 40 && abs(v.translation.height) < 40 { focused = false }
                            })
                    )
            } else {
                ScrollView { content }.scrollDismissesKeyboard(.interactively)
            }
        }
        .ignoresSafeArea(.keyboard)
        .navigationTitle(closesOnTouch ? "Middle touch" : "Middle")
    }
}

/// Text drawn only in pixels, as a canvas-rendered app (Flutter, a game) has it: the drawing is
/// hidden from accessibility, so no element has its words. A tap on the drawing says which half
/// it landed in, in a text the tree has.
struct DrawnScreen: View {
    @State private var last = "none"

    var body: some View {
        VStack(spacing: 24) {
            GeometryReader { geo in
                Canvas { ctx, size in
                    ctx.draw(Text("Left word").font(.title).bold(), at: CGPoint(x: size.width * 0.25, y: 40))
                    ctx.draw(Text("Right word").font(.title).bold(), at: CGPoint(x: size.width * 0.75, y: 40))
                    ctx.draw(Text("Drawn only in pixels").font(.title2), at: CGPoint(x: size.width / 2, y: 120))
                }
                .contentShape(Rectangle())
                .gesture(SpatialTapGesture().onEnded { v in last = v.location.x < geo.size.width / 2 ? "left" : "right" })
            }
            .frame(height: 160)
            .accessibilityHidden(true)
            Text("Last drawn tap: \(last)").accessibilityIdentifier("drawn-tap")
            Spacer()
        }
        .padding(24)
        .navigationTitle("Drawn")
    }
}

/// A sign-in form that is one accessibility element (React Native's accessible={true} on its
/// container): iOS gives it one label, its texts joined ("Use tester, Email, Password, SIGN
/// IN"), and no element of its own to the button. "SIGN IN" is drawn once more above the form,
/// outside it, where a tap does something else.
struct MergedScreen: View {
    @State private var status = "Nothing tapped"

    var body: some View {
        VStack(spacing: 32) {
            Canvas { ctx, size in
                ctx.draw(Text("SIGN IN").font(.headline), at: CGPoint(x: size.width / 2, y: size.height / 2))
            }
            .frame(height: 50)
            .contentShape(Rectangle())
            .onTapGesture { status = "Decoy tapped" }
            .accessibilityHidden(true)
            VStack(spacing: 16) {
                Text("Use tester")
                Text("Email")
                Text("Password")
                Button("SIGN IN") { status = "Signed in" }
                    .buttonStyle(.borderedProminent)
            }
            // One element whose label holds its children's texts, the button's among them, and
            // no element for any child, as a React Native view marked `accessible` shows
            // (tam/flattened_login). `.combine` would not do: it leaves the button, and each
            // text, an element of its own as well.
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("Use tester, Email, Password, SIGN IN")
            Text(status).accessibilityIdentifier("merged-status")
            Spacer()
        }
        .padding(24)
        .navigationTitle("Merged")
    }
}

struct LongList: View {
    var body: some View {
        List(1...200, id: \.self) { i in
            Text("Row \(i)").accessibilityIdentifier("row-\(i)")
        }
        .navigationTitle("Long list")
    }
}

/// A Throw button whose tap counts and throws confetti for three seconds: 40 pieces with no id
/// or label, thrown anew every 30 ms, each an accessibility element (an Other, as React Native's
/// views are), as the benchmark app's confetti scene.
struct ConfettiScreen: View {
    @State private var thrown = 0
    @State private var until = Date.distantPast

    var body: some View {
        ZStack {
            Pieces(until: until).allowsHitTesting(false)
            VStack(spacing: 16) {
                Button("Throw") {
                    thrown += 1
                    until = Date(timeIntervalSinceNow: 3)
                }
                Text("Thrown: \(thrown)")
            }
        }
        .navigationTitle("Confetti")
    }

    struct Pieces: UIViewRepresentable {
        let until: Date

        func makeUIView(context: Context) -> UIView {
            let v = UIView()
            context.coordinator.view = v
            context.coordinator.timer = Timer.scheduledTimer(withTimeInterval: 0.03, repeats: true) { _ in context.coordinator.tick() }
            return v
        }

        func updateUIView(_ v: UIView, context: Context) {
            context.coordinator.until = until
        }

        func makeCoordinator() -> Coordinator { Coordinator() }

        final class Coordinator {
            weak var view: UIView?
            var timer: Timer?
            var until = Date.distantPast
            deinit { timer?.invalidate() }

            func tick() {
                guard let v = view else { return }
                v.subviews.forEach { $0.removeFromSuperview() }
                guard Date() < until else { return }
                for _ in 0..<40 {
                    let p = UIView(frame: CGRect(x: .random(in: 0...max(v.bounds.width - 8, 1)), y: .random(in: 0...max(v.bounds.height - 8, 1)), width: 8, height: 8))
                    p.backgroundColor = [.systemRed, .systemBlue, .systemGreen, .systemYellow].randomElement()
                    p.isAccessibilityElement = true
                    v.addSubview(p)
                }
            }
        }
    }
}
