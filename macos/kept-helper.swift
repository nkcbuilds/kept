// kept-helper: the macOS frameworks Kept uses, behind a small command line. build.rs compiles
// it on macOS and Kept carries it inside itself (see src/macos.rs); Windows has the same
// features through WIC, the shell, Windows.Data.Pdf and Windows.Media.Ocr.
//
//   decode <file> <max side>   ImageIO (HEIC, AVIF, RAW, anything macOS reads), upright
//   thumb <file> <size>        Quick Look's thumbnail (fonts, PSD, Office, Keynote…)
//   pdf <file> <width>         PDFKit: the first page, on white
//   ocr <file>                 Vision: the text in a picture, one line per line
//   clip-count                 the pasteboard's change count
//   clip-image                 the picture on the pasteboard, as PNG bytes
//
// Pictures go to stdout as a 16-byte header (width, height, then two numbers that depend on
// the command, little-endian u32) and width × height premultiplied RGBA bytes.

import AppKit
import Foundation
import ImageIO
import PDFKit
import QuickLookThumbnailing
import Vision

func fail(_ message: String) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(1)
}

func emit(_ image: CGImage, _ a: Int, _ b: Int) {
    let w = image.width, h = image.height
    var pixels = [UInt8](repeating: 0, count: w * h * 4)
    let drawn = pixels.withUnsafeMutableBytes { buf -> Bool in
        guard let ctx = CGContext(
            data: buf.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return false }
        ctx.interpolationQuality = .high
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return true
    }
    if !drawn { fail("couldn't draw the picture") }
    var header = Data()
    for n in [w, h, a, b] {
        var v = UInt32(truncatingIfNeeded: n).littleEndian
        header.append(Data(bytes: &v, count: 4))
    }
    FileHandle.standardOutput.write(header)
    FileHandle.standardOutput.write(Data(pixels))
}

func decode(_ path: String, _ maxSide: Int) {
    guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil) else { fail("can't open") }
    let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any] ?? [:]
    var w = props[kCGImagePropertyPixelWidth] as? Int ?? 0
    var h = props[kCGImagePropertyPixelHeight] as? Int ?? 0
    if let o = props[kCGImagePropertyOrientation] as? Int, o >= 5 { swap(&w, &h) }
    let longest = max(w, h)
    let opts: [CFString: Any] = [
        kCGImageSourceCreateThumbnailWithTransform: true,
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceShouldCacheImmediately: true,
        kCGImageSourceThumbnailMaxPixelSize: maxSide > 0 && longest > 0 ? min(maxSide, longest) : max(longest, 1),
    ]
    guard let image = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { fail("can't decode") }
    emit(image, w > 0 ? w : image.width, h > 0 ? h : image.height)
}

/// What Quick Look's completion handler (on another queue) hands back; the semaphore orders it.
final class Made: @unchecked Sendable {
    var image: CGImage?
}

func thumb(_ path: String, _ size: Int) {
    let request = QLThumbnailGenerator.Request(
        fileAt: URL(fileURLWithPath: path), size: CGSize(width: size, height: size), scale: 1,
        representationTypes: .thumbnail)
    let done = DispatchSemaphore(value: 0)
    let made = Made()
    QLThumbnailGenerator.shared.generateBestRepresentation(for: request) { rep, _ in
        made.image = rep?.cgImage
        done.signal()
    }
    if done.wait(timeout: .now() + 20) == .timedOut { fail("Quick Look took too long") }
    guard let image = made.image else { fail("no thumbnail") }
    emit(image, 0, 0)
}

func pdf(_ path: String, _ width: Int) {
    guard let doc = PDFDocument(url: URL(fileURLWithPath: path)), let page = doc.page(at: 0) else { fail("can't open the PDF") }
    var box = page.bounds(for: .mediaBox).size
    if page.rotation % 180 != 0 { box = CGSize(width: box.height, height: box.width) }
    guard box.width > 0, box.height > 0 else { fail("empty page") }
    let w = CGFloat(width), h = (CGFloat(width) * box.height / box.width).rounded()
    let ctx = CGContext(
        data: nil, width: Int(w), height: Int(h), bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
    ctx.interpolationQuality = .high
    ctx.scaleBy(x: w / box.width, y: h / box.height)
    page.draw(with: .mediaBox, to: ctx)
    guard let image = ctx.makeImage() else { fail("can't draw the page") }
    emit(image, doc.pageCount, 0)
}

func ocr(_ path: String) {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = true
    if #available(macOS 13.0, *) { request.automaticallyDetectsLanguage = true }
    let handler = VNImageRequestHandler(url: URL(fileURLWithPath: path), options: [:])
    do { try handler.perform([request]) } catch { fail("Vision: \(error.localizedDescription)") }
    let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first?.string }
    print(lines.joined(separator: "\n"))
}

func clipImage() {
    let pb = NSPasteboard.general
    if let png = pb.data(forType: .png) {
        FileHandle.standardOutput.write(png)
        return
    }
    if let tiff = pb.data(forType: .tiff), let rep = NSBitmapImageRep(data: tiff), let png = rep.representation(using: .png, properties: [:]) {
        FileHandle.standardOutput.write(png)
        return
    }
    exit(2)
}

let args = CommandLine.arguments
func arg(_ i: Int) -> String {
    if i >= args.count { fail("missing argument \(i)") }
    return args[i]
}
switch args.count > 1 ? args[1] : "" {
case "decode": decode(arg(2), Int(arg(3)) ?? 0)
case "thumb": thumb(arg(2), Int(arg(3)) ?? 512)
case "pdf": pdf(arg(2), Int(arg(3)) ?? 1024)
case "ocr": ocr(arg(2))
case "clip-count": print(NSPasteboard.general.changeCount)
case "clip-image": clipImage()
case "version": print("1")
default: fail("usage: kept-helper decode|thumb|pdf|ocr|clip-count|clip-image …")
}
