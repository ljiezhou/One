#!/usr/bin/env swift
import AppKit
import Foundation

let args = CommandLine.arguments
let outPng = args.count > 1 ? args[1] : "/tmp/one_icon_1024.png"

let size: CGFloat = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: Int(size),
    pixelsHigh: Int(size),
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
)!

NSGraphicsContext.saveGraphicsState()
let ctx = NSGraphicsContext(bitmapImageRep: rep)!
NSGraphicsContext.current = ctx
let cg = ctx.cgContext

// Clear background
cg.clear(CGRect(x: 0, y: 0, width: size, height: size))

// macOS-style rounded squircle padding
let inset: CGFloat = 92
let cardRect = CGRect(x: inset, y: inset, width: size - inset * 2, height: size - inset * 2)
let radius: CGFloat = 190
let path = NSBezierPath(roundedRect: cardRect, xRadius: radius, yRadius: radius)

// Deep dark indigo-slate gradient background
NSGraphicsContext.saveGraphicsState()
path.addClip()
let colors = [
    NSColor(calibratedRed: 0.11, green: 0.14, blue: 0.24, alpha: 1.0),
    NSColor(calibratedRed: 0.06, green: 0.07, blue: 0.11, alpha: 1.0),
]
let grad = NSGradient(colors: colors)!
grad.draw(in: cardRect, angle: -90)

// Subtle top highlight rim
let glowRect = CGRect(x: inset - 40, y: size * 0.52, width: size - inset * 2 + 80, height: size * 0.45)
let glowGrad = NSGradient(
    starting: NSColor(calibratedRed: 0.42, green: 0.55, blue: 1.0, alpha: 0.22),
    ending: NSColor(calibratedRed: 0.42, green: 0.55, blue: 1.0, alpha: 0.0)
)!
glowGrad.draw(in: NSBezierPath(ovalIn: glowRect), relativeCenterPosition: .zero)
NSGraphicsContext.restoreGraphicsState()

// Crisp outer border
NSColor(calibratedRed: 0.38, green: 0.51, blue: 0.96, alpha: 0.55).setStroke()
path.lineWidth = 10
path.stroke()

// Draw crisp ">_" terminal prompt symbol
let prompt = NSBezierPath()
prompt.lineWidth = 68
prompt.lineCapStyle = .round
prompt.lineJoinStyle = .round
prompt.move(to: NSPoint(x: 270, y: 650))
prompt.line(to: NSPoint(x: 455, y: 512))
prompt.line(to: NSPoint(x: 270, y: 374))
NSColor(calibratedRed: 0.45, green: 0.62, blue: 1.0, alpha: 1.0).setStroke()
prompt.stroke()

let cursor = NSBezierPath(roundedRect: CGRect(x: 520, y: 344, width: 220, height: 64), xRadius: 28, yRadius: 28)
NSColor(calibratedRed: 0.45, green: 0.85, blue: 0.79, alpha: 1.0).setFill()
cursor.fill()

NSGraphicsContext.restoreGraphicsState()

let pngData = rep.representation(using: .png, properties: [:])!
try pngData.write(to: URL(fileURLWithPath: outPng))
