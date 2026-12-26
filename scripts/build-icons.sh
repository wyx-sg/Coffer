#!/usr/bin/env bash
# Reproducibly build Axrel macOS app icon (.icns + PNGs) and Menu Bar template icons
# from canonical SVG sources under assets/brand/.
#
# Uses `rsvg-convert` when available, otherwise falls back to macOS built-in Swift + WebKit
# (transparent WKWebView snapshot) so it works out-of-the-box on any macOS 13+ machine.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_SVG="$ROOT_DIR/assets/brand/axrel-app-icon.svg"
TRAY_SVG="$ROOT_DIR/assets/brand/axrel-tray-template.svg"
TRAY_ALERT_SVG="$ROOT_DIR/assets/brand/axrel-tray-alert-template.svg"
ICONS_DIR="$ROOT_DIR/crates/axrel-desktop/src-tauri/icons"

for src in "$APP_SVG" "$TRAY_SVG" "$TRAY_ALERT_SVG"; do
  if [ ! -f "$src" ]; then
    echo "ERROR: missing SVG source: $src" >&2
    exit 1
  fi
done

mkdir -p "$ICONS_DIR"
TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

render_svg_png() {
  local svg="$1"
  local size="$2"
  local out="$3"
  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w "$size" -h "$size" "$svg" -o "$out"
    return 0
  fi

  local renderer="$TMP_DIR/svg2png.swift"
  if [ ! -f "$renderer" ]; then
    cat >"$renderer" <<'SWIFT'
import AppKit
import Foundation
import WebKit

final class SvgRenderer: NSObject, WKNavigationDelegate {
    let svgPath: String
    let size: Int
    let outPath: String
    let webView: WKWebView

    init(svgPath: String, size: Int, outPath: String) {
        self.svgPath = svgPath
        self.size = size
        self.outPath = outPath
        let config = WKWebViewConfiguration()
        self.webView = WKWebView(frame: NSRect(x: 0, y: 0, width: size, height: size), configuration: config)
        super.init()
        self.webView.navigationDelegate = self
        self.webView.setValue(false, forKey: "drawsBackground")
    }

    func start() {
        guard let svg = try? String(contentsOfFile: svgPath, encoding: .utf8) else {
            fputs("ERROR: could not read SVG \(svgPath)\n", stderr)
            exit(1)
        }
        let html = """
        <!doctype html>
        <html>
          <head>
            <meta charset="utf-8">
            <style>
              html, body {
                margin: 0;
                padding: 0;
                width: \(size)px;
                height: \(size)px;
                background: transparent;
                overflow: hidden;
              }
              svg {
                display: block;
                width: \(size)px;
                height: \(size)px;
              }
            </style>
          </head>
          <body>\(svg)</body>
        </html>
        """
        webView.loadHTMLString(html, baseURL: nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) {
            let snapConfig = WKSnapshotConfiguration()
            snapConfig.rect = CGRect(x: 0, y: 0, width: self.size, height: self.size)
            snapConfig.snapshotWidth = NSNumber(value: self.size)
            webView.takeSnapshot(with: snapConfig) { image, error in
                if let error = error {
                    fputs("ERROR: snapshot failed: \(error)\n", stderr)
                    exit(1)
                }
                guard let image = image,
                      let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
                    fputs("ERROR: failed to obtain CGImage\n", stderr)
                    exit(1)
                }
                // Force exact pixel dimensions (1x scale) in RGBA PNG regardless of display backingScaleFactor
                let rep = NSBitmapImageRep(
                    bitmapDataPlanes: nil,
                    pixelsWide: self.size,
                    pixelsHigh: self.size,
                    bitsPerSample: 8,
                    samplesPerPixel: 4,
                    hasAlpha: true,
                    isPlanar: false,
                    colorSpaceName: .deviceRGB,
                    bytesPerRow: 0,
                    bitsPerPixel: 0
                )
                guard let bitmap = rep else {
                    fputs("ERROR: failed to allocate bitmap\n", stderr)
                    exit(1)
                }
                NSGraphicsContext.saveGraphicsState()
                if let ctx = NSGraphicsContext(bitmapImageRep: bitmap) {
                    NSGraphicsContext.current = ctx
                    ctx.imageInterpolation = .high
                    NSColor.clear.setFill()
                    NSRect(x: 0, y: 0, width: self.size, height: self.size).fill()
                    ctx.cgContext.draw(cgImage, in: CGRect(x: 0, y: 0, width: self.size, height: self.size))
                }
                NSGraphicsContext.restoreGraphicsState()
                guard let png = bitmap.representation(using: .png, properties: [:]) else {
                    fputs("ERROR: failed to encode PNG\n", stderr)
                    exit(1)
                }
                do {
                    try png.write(to: URL(fileURLWithPath: self.outPath))
                    exit(0)
                } catch {
                    fputs("ERROR: failed to write PNG: \(error)\n", stderr)
                    exit(1)
                }
            }
        }
    }
}

let args = CommandLine.arguments
guard args.count == 4, let size = Int(args[2]), size > 0 else {
    fputs("Usage: svg2png <input.svg> <size> <output.png>\n", stderr)
    exit(2)
}
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let renderer = SvgRenderer(svgPath: args[1], size: size, outPath: args[3])
renderer.start()
app.run()
SWIFT
  fi

  local bin="$TMP_DIR/svg2png"
  if [ ! -x "$bin" ]; then
    swiftc -O "$renderer" -o "$bin" -framework AppKit -framework WebKit
  fi
  "$bin" "$svg" "$size" "$out"
}

echo "==> Rendering 1024x1024 master app icon"
render_svg_png "$APP_SVG" 1024 "$ICONS_DIR/icon.png"

echo "==> Generating Tauri PNG icon sizes"
for sz in 32 128 256; do
  case "$sz" in
    32)  dst="$ICONS_DIR/32x32.png" ;;
    128) dst="$ICONS_DIR/128x128.png" ;;
    256) dst="$ICONS_DIR/128x128@2x.png" ;;
  esac
  sips -z "$sz" "$sz" "$ICONS_DIR/icon.png" --out "$dst" >/dev/null
done

echo "==> Building complete macOS icon.icns iconset"
ICONSET="$TMP_DIR/Axrel.iconset"
mkdir -p "$ICONSET"
for spec in \
  "16:icon_16x16.png" \
  "32:icon_16x16@2x.png" \
  "32:icon_32x32.png" \
  "64:icon_32x32@2x.png" \
  "128:icon_128x128.png" \
  "256:icon_128x128@2x.png" \
  "256:icon_256x256.png" \
  "512:icon_256x256@2x.png" \
  "512:icon_512x512.png" \
  "1024:icon_512x512@2x.png"
do
  sz="${spec%%:*}"
  name="${spec#*:}"
  if [ "$sz" = "1024" ]; then
    cp "$ICONS_DIR/icon.png" "$ICONSET/$name"
  else
    sips -z "$sz" "$sz" "$ICONS_DIR/icon.png" --out "$ICONSET/$name" >/dev/null
  fi
done
iconutil -c icns "$ICONSET" -o "$ICONS_DIR/icon.icns"

echo "==> Rendering 36x36 @2x macOS Menu Bar template icons"
render_svg_png "$TRAY_SVG" 36 "$ICONS_DIR/tray-template@2x.png"
render_svg_png "$TRAY_ALERT_SVG" 36 "$ICONS_DIR/tray-alert-template@2x.png"

echo "build-icons: OK"
ls -lh "$ICONS_DIR"
