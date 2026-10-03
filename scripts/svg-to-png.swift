// 把 SVG 渲染成 PNG（保持透明背景）：
//
//   swift scripts/svg-to-png.swift <输入.svg> <输出.png> <边长 px>
//
// 为什么不用 qlmanage：QuickLook 缩略图会把 SVG 合成到白底上，产出的 PNG 四角是
// (255,255,255,255)；打成 .icns 后被 macOS 遮成圆角，就露出一个白色方块
// （2026-10-03 实测：应用图标在 Dock / Finder / 关于对话框里都带白底）。
// 这里改用 AppKit 的 NSImage，渲染完顺带校验四角必须透明，防止再退回白底渲染。
import AppKit

func fail(_ message: String, _ code: Int32) -> Never {
    FileHandle.standardError.write("svg-to-png: \(message)\n".data(using: .utf8)!)
    exit(code)
}

let args = CommandLine.arguments
guard args.count == 4, let size = Int(args[3]), size > 0 else {
    fail("用法: swift svg-to-png.swift <输入.svg> <输出.png> <边长 px>", 2)
}
let svgPath = args[1]
let outPath = args[2]

guard let image = NSImage(contentsOfFile: svgPath) else {
    fail("无法解析 SVG：\(svgPath)", 3)
}
guard let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
) else {
    fail("位图创建失败（\(size)×\(size)）", 4)
}

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
image.draw(in: NSRect(x: 0, y: 0, width: size, height: size))
NSGraphicsContext.restoreGraphicsState()

// 自检：四角必须全透明，否则说明又渲染上了不透明底
let corners = [(0, 0), (size - 1, 0), (0, size - 1), (size - 1, size - 1)]
for (x, y) in corners {
    guard let color = rep.colorAt(x: x, y: y), color.alphaComponent == 0 else {
        fail("四角不透明（\(x),\(y)）——背景没渲染成透明，拒绝写出白底图标", 5)
    }
}

guard let png = rep.representation(using: .png, properties: [:]) else {
    fail("PNG 编码失败", 6)
}
do {
    try png.write(to: URL(fileURLWithPath: outPath))
} catch {
    fail("写入失败：\(outPath)（\(error.localizedDescription)）", 7)
}
print("svg-to-png: \(outPath) \(size)×\(size) 透明底")
