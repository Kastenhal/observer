import SwiftUI
import WebKit
import UniformTypeIdentifiers

// Where the web app comes from.
// Built-in: the copy inside the app, served over a private "observer://"
// address (works offline, nothing loaded from the internet).
// Live: the newest version from GitHub, so web changes show up without
// reinstalling. The two keep separate notes (different addresses).
enum WebSource {
    static let key = "observer.liveWeb"
    static let builtIn = URL(string: "observer://app/index.html")!
    static let live = URL(string: "https://kastenhal.github.io/observer/")!
}

struct WebAppView: UIViewRepresentable {
    @AppStorage(WebSource.key) private var live = false

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(BundleSchemeHandler(), forURLScheme: "observer")
        config.websiteDataStore = .default()
        config.allowsInlineMediaPlayback = true
        let web = WKWebView(frame: .zero, configuration: config)
        web.isOpaque = false
        web.backgroundColor = .systemBackground
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.scrollView.bounces = false
        web.navigationDelegate = context.coordinator
        if #available(iOS 16.4, *) { web.isInspectable = true }
        context.coordinator.show(live ? WebSource.live : WebSource.builtIn, in: web)
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {
        let want = live ? WebSource.live : WebSource.builtIn
        if context.coordinator.current != want { context.coordinator.show(want, in: web) }
    }

    final class Coordinator: NSObject, WKNavigationDelegate {
        var current: URL?

        func show(_ url: URL, in web: WKWebView) {
            current = url
            var req = URLRequest(url: url)
            if url.scheme == "https" { req.cachePolicy = .reloadIgnoringLocalCacheData }
            web.load(req)
        }

        // Live but offline (or GitHub down): fall back to the built-in copy.
        func webView(_ web: WKWebView, didFailProvisionalNavigation nav: WKNavigation!, withError error: Error) {
            if current == WebSource.live { show(WebSource.builtIn, in: web) }
        }
    }
}

final class BundleSchemeHandler: NSObject, WKURLSchemeHandler {
    private let root = Bundle.main.resourceURL!.appendingPathComponent("web")

    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url else { return }
        var path = url.path
        if path.isEmpty || path == "/" { path = "/index.html" }
        let file = root.appendingPathComponent(String(path.dropFirst()))
        guard file.standardizedFileURL.path.hasPrefix(root.standardizedFileURL.path),
              let data = try? Data(contentsOf: file) else {
            task.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        let mime = UTType(filenameExtension: file.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                                       headerFields: ["Content-Type": mime, "Content-Length": "\(data.count)"])!
        task.didReceive(response)
        task.didReceive(data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}
