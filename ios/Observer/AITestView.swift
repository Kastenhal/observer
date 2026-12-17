import SwiftUI
import UIKit
import os
import MLXLLM
import MLXLMCommon
import MLXHuggingFace
import HuggingFace
import Tokenizers

// Native AI test: the same job as ai-test.html, but running on Apple's MLX
// directly on the phone's GPU, outside Safari's memory limit.
struct ModelChoice: Identifiable {
    let id: Int
    let name: String
    let note: String
    let config: ModelConfiguration
}

let choices: [ModelChoice] = [
    ModelChoice(id: 0, name: "Light: Gemma 3 1B", note: "~0.7 GB", config: LLMRegistry.gemma3_1B_qat_4bit),
    ModelChoice(id: 1, name: "Standard: Qwen 3.5 2B", note: "~1.2 GB", config: LLMRegistry.qwen3_5_2b_4bit),
    ModelChoice(id: 2, name: "Best: Gemma 4 E2B", note: "~2.6 GB", config: LLMRegistry.gemma4_e2b_it_4bit),
    ModelChoice(id: 3, name: "Bigger: Gemma 4 E4B", note: "~3.7 GB", config: LLMRegistry.gemma4_e4b_it_4bit),
]

let sampleNote = "Woke up late, coffee with Sam at the bakery on 5th. Felt tired but happy. Thinking about quitting the gym and running outside instead. Need to call mum and pay the electric bill by Friday."
let prompt = """
Split this note into parts. Answer only with JSON: {"where":[],"doing":[],"feeling":[],"thinking":[],"todos":[],"people":[],"places":[]}. Use the writer's own words.

Note: \(sampleNote)
"""

private let stageKey = "observer.aiTest.stage"

private func freeMemoryGB() -> String {
    String(format: "%.1f GB", Double(os_proc_available_memory()) / 1_073_741_824)
}

@MainActor
final class AITest: ObservableObject {
    @Published var pick = 1
    @Published var status = "Ready. Use Wi-Fi: the first download is large."
    @Published var output = ""
    @Published var busy = false
    @Published var warning = ""
    var log: [String] = []

    init() {
        let d = UserDefaults.standard
        if let last = d.string(forKey: stageKey), last != "done" {
            warning = "Last run (\(last)) stopped before it finished. iOS most likely closed the app for using too much memory. Try a smaller model."
            log.append("PREVIOUS RUN: \(warning)")
        }
        d.removeObject(forKey: stageKey)
        log.append("Device: \(UIDevice.current.model), iOS \(UIDevice.current.systemVersion)")
        log.append("Phone memory: \(String(format: "%.1f GB", Double(ProcessInfo.processInfo.physicalMemory) / 1_073_741_824))")
        log.append("Free for this app: \(freeMemoryGB()) (was 3.3 GB before the memory switch)")
    }

    func run() async {
        let choice = choices[pick]
        busy = true
        output = ""
        warning = ""
        log.append("--- run: \(choice.name)")
        UserDefaults.standard.set("\(choice.name), loading", forKey: stageKey)
        status = "Downloading and loading \(choice.name)… (first time can take a few minutes)"
        do {
            let t0 = Date()
            let configuration = choice.config
            let model = try await #huggingFaceLoadModelContainer(configuration: configuration)
            let load = Date().timeIntervalSince(t0)
            log.append(String(format: "loaded in %.1f s, free after load: %@", load, freeMemoryGB()))
            UserDefaults.standard.set("\(choice.name), writing", forKey: stageKey)
            status = "Model ready. Splitting a sample brain dump…"

            let session = ChatSession(model)
            let t1 = Date()
            var text = ""
            var pieces = 0
            for try await chunk in session.streamResponse(to: prompt) {
                text += chunk
                pieces += 1
                output = text
            }
            let secs = Date().timeIntervalSince(t1)
            UserDefaults.standard.set("done", forKey: stageKey)
            // Chunks arrive in batches, so estimate tokens from length (~4 characters each).
            let tokens = max(pieces, text.count / 4)
            let speed = Double(tokens) / max(secs, 0.001)
            log.append(String(format: "answer: ~%d tokens (%d characters) in %.1f s, ~%.1f tokens/s", tokens, text.count, secs, speed))
            log.append("output: \(text)")
            status = String(format: "It works. Loaded in %.0f s, about %.0f tokens per second.", load, speed)
        } catch {
            UserDefaults.standard.removeObject(forKey: stageKey)
            log.append("error: \(error)")
            status = "Failed: \(error.localizedDescription)"
        }
        busy = false
    }

    func deleteModels() {
        let fm = FileManager.default
        var removed = 0
        for dir in [FileManager.SearchPathDirectory.documentDirectory, .cachesDirectory, .applicationSupportDirectory] {
            guard let base = fm.urls(for: dir, in: .userDomainMask).first else { continue }
            for name in ["huggingface", "models"] {
                let url = base.appendingPathComponent(name)
                if (try? fm.removeItem(at: url)) != nil { removed += 1 }
            }
        }
        status = removed > 0 ? "Downloaded models deleted." : "No downloaded models found."
    }
}

struct AITestView: View {
    @StateObject private var test = AITest()
    @AppStorage(WebSource.key) private var live = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Toggle("Live: newest version from GitHub", isOn: $live)
                } header: {
                    Text("App source")
                } footer: {
                    Text(live ? "Web changes show up when you reopen the app. Needs internet; offline it falls back to the built-in copy. Live keeps its own notes." : "Built-in copy, works offline. Your notes live here.")
                }
                if !test.warning.isEmpty {
                    Section { Text(test.warning).foregroundStyle(.red) }
                }
                Section {
                    Picker("Model", selection: $test.pick) {
                        ForEach(choices) { c in
                            VStack(alignment: .leading) {
                                Text(c.name)
                                Text(c.note).font(.footnote).foregroundStyle(.secondary)
                            }.tag(c.id)
                        }
                    }
                    .pickerStyle(.inline)
                    .labelsHidden()
                } footer: {
                    Text("Everything stays on this phone. The model downloads once from Hugging Face, then loads from the phone.")
                }
                Section {
                    Button(test.busy ? "Working…" : "Download and test") { Task { await test.run() } }
                        .disabled(test.busy)
                    Text(test.status).font(.callout).foregroundStyle(.secondary)
                }
                if !test.output.isEmpty {
                    Section("Sample note") { Text(sampleNote).font(.footnote) }
                    Section("Observer's split") { Text(test.output).font(.system(.footnote, design: .monospaced)) }
                }
                Section {
                    Button("Copy results") {
                        UIPasteboard.general.string = test.log.joined(separator: "\n")
                        test.status = "Results copied. Paste them to Claude."
                    }
                    Button("Delete downloaded models", role: .destructive) { test.deleteModels() }
                        .disabled(test.busy)
                }
            }
            .navigationTitle("Test")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
    }
}
