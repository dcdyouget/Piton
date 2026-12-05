// Piton's original vector app mark; renders the bundle's PNG/ICNS source.
import AppKit
let output = CommandLine.arguments[1]
let size = 1024
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
NSColor.clear.setFill()
NSRect(x: 0, y: 0, width: size, height: size).fill()
let tile = NSBezierPath(roundedRect: NSRect(x: 64, y: 64, width: 896, height: 896), xRadius: 198, yRadius: 198)
NSGradient(starting: NSColor(srgbRed: 0.12, green: 0.25, blue: 0.29, alpha: 1),
           ending: NSColor(srgbRed: 0.025, green: 0.08, blue: 0.12, alpha: 1))!.draw(in: tile, angle: 80)
// A mountain ridge with a cut-out climbing route: a simple P-shaped piton.
let mark = NSBezierPath()
mark.move(to: NSPoint(x: 265, y: 250))
mark.line(to: NSPoint(x: 265, y: 774))
mark.line(to: NSPoint(x: 554, y: 774))
mark.curve(to: NSPoint(x: 758, y: 570), controlPoint1: NSPoint(x: 682, y: 774), controlPoint2: NSPoint(x: 758, y: 698))
mark.curve(to: NSPoint(x: 554, y: 366), controlPoint1: NSPoint(x: 758, y: 442), controlPoint2: NSPoint(x: 682, y: 366))
mark.line(to: NSPoint(x: 406, y: 366))
mark.line(to: NSPoint(x: 406, y: 250))
mark.close()
mark.move(to: NSPoint(x: 406, y: 505))
mark.line(to: NSPoint(x: 548, y: 505))
mark.curve(to: NSPoint(x: 614, y: 570), controlPoint1: NSPoint(x: 592, y: 505), controlPoint2: NSPoint(x: 614, y: 527))
mark.curve(to: NSPoint(x: 548, y: 635), controlPoint1: NSPoint(x: 614, y: 613), controlPoint2: NSPoint(x: 592, y: 635))
mark.line(to: NSPoint(x: 406, y: 635))
mark.close()
mark.windingRule = .evenOdd
NSColor(srgbRed: 0.82, green: 0.96, blue: 0.64, alpha: 1).setFill()
mark.fill()
NSGraphicsContext.restoreGraphicsState()
try bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: output))
