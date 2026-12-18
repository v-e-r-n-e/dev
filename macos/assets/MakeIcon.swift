import AppKit

let dir = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
  for scale in [1, 2] {
    let px = size * scale
    let bitmap = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px,
      bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
      colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let factor = CGFloat(px) / 1024
    let t = NSAffineTransform()
    t.scale(by: factor)
    t.concat()
    let base = NSBezierPath(
      roundedRect: NSRect(x: 96, y: 96, width: 832, height: 832), xRadius: 184, yRadius: 184)
    NSGradient(
      starting: NSColor(srgbRed: 0.10, green: 0.25, blue: 0.32, alpha: 1),
      ending: NSColor(srgbRed: 0.03, green: 0.09, blue: 0.13, alpha: 1))!.draw(in: base, angle: -90)
    let mint = NSColor(srgbRed: 0.39, green: 0.91, blue: 0.76, alpha: 1)
    let prompt = NSBezierPath()
    prompt.move(to: NSPoint(x: 308, y: 651))
    prompt.line(to: NSPoint(x: 460, y: 499))
    prompt.line(to: NSPoint(x: 308, y: 347))
    prompt.move(to: NSPoint(x: 542, y: 345))
    prompt.line(to: NSPoint(x: 715, y: 345))
    prompt.lineWidth = 66
    prompt.lineCapStyle = .round
    prompt.lineJoinStyle = .round
    mint.setStroke()
    prompt.stroke()
    mint.setFill()
    NSBezierPath(ovalIn: NSRect(x: 616, y: 607, width: 134, height: 134)).fill()
    NSGraphicsContext.restoreGraphicsState()
    let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
    try bitmap.representation(using: .png, properties: [:])!.write(
      to: dir.appendingPathComponent(name))
  }
}
