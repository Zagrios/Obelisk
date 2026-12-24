import AppKit
import SwiftUI

/// An Added program's cover: the image its player chose, else its icon over
/// colors of its own, above its title.
struct AddedCover: View {
    let program: AddedProgram

    var body: some View {
        if let cover = program.cover {
            StorefrontArtwork(imageURL: URL(fileURLWithPath: cover).absoluteString)
        } else {
            ZStack {
                AddedBackdrop(title: program.title)
                VStack(spacing: 14) {
                    AddedProgramIcon(program: program)
                        .frame(width: 84, height: 84)
                        .shadow(color: .black.opacity(0.35), radius: 10, y: 5)
                    Text(program.title)
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(.white)
                        .multilineTextAlignment(.center)
                        .lineLimit(3)
                        .minimumScaleFactor(0.8)
                        .shadow(color: .black.opacity(0.4), radius: 4)
                        .padding(.horizontal, 14)
                }
            }
            .accessibilityHidden(true)
        }
    }
}

/// An Added program's wide artwork: the image its player chose, else its
/// icon, large and blurred, over its colors.
struct AddedHeroArtwork: View {
    let program: AddedProgram

    var body: some View {
        if let hero = program.hero {
            StorefrontArtwork(imageURL: URL(fileURLWithPath: hero).absoluteString, maxPixelSize: 2048)
        } else {
            ZStack {
                AddedBackdrop(title: program.title)
                AddedProgramIcon(program: program)
                    .frame(width: 420, height: 420)
                    .blur(radius: 60)
                    .opacity(0.7)
            }
            .clipped()
            .accessibilityHidden(true)
        }
    }
}

/// An Added program's title over its wide artwork, which shows no name.
struct AddedHeroLogo: View {
    let program: AddedProgram

    var body: some View {
        HStack(spacing: 14) {
            AddedProgramIcon(program: program)
                .frame(width: 56, height: 56)
            Text(program.title)
                .font(.system(size: 34, weight: .heavy))
                .foregroundStyle(.white)
                .lineLimit(2)
        }
    }
}

/// The icon a program holds: a Windows program's, a Mac application's as
/// Finder shows it, else a symbol.
struct AddedProgramIcon: View {
    let program: AddedProgram

    var body: some View {
        if let icon = program.icon {
            CachedArtwork(url: URL(fileURLWithPath: icon), maxPixelSize: 512) { image in
                image.resizable().interpolation(.high).scaledToFit()
            } placeholder: {
                symbol
            }
        } else if program.kind == .mac {
            Image(nsImage: ApplicationIcons.icon(of: program.path))
                .resizable()
                .scaledToFit()
        } else {
            symbol
        }
    }

    private var symbol: some View {
        Image(systemName: program.isInstaller ? "shippingbox" : "app.dashed")
            .resizable()
            .scaledToFit()
            .fontWeight(.light)
            .foregroundStyle(.white.opacity(0.85))
            .padding(10)
    }
}

/// Mac applications' icons as Finder shows them, looked up once for every
/// card, shelf and hero that shows one.
@MainActor
private enum ApplicationIcons {
    private static let icons = NSCache<NSString, NSImage>()

    static func icon(of path: String) -> NSImage {
        if let icon = icons.object(forKey: path as NSString) { return icon }
        let icon = NSWorkspace.shared.icon(forFile: path)
        icons.setObject(icon, forKey: path as NSString)
        return icon
    }
}

/// Two colors of a program's own, picked from its title so they stay the
/// same from one start to the next.
private struct AddedBackdrop: View {
    let title: String

    var body: some View {
        // FNV-1a: `hashValue` changes with each start.
        let hash = title.unicodeScalars.reduce(UInt32(2_166_136_261)) { ($0 ^ $1.value) &* 16_777_619 }
        let hue = Double(hash % 360) / 360
        LinearGradient(
            colors: [Color(hue: hue, saturation: 0.55, brightness: 0.55),
                     Color(hue: (hue + 0.12).truncatingRemainder(dividingBy: 1), saturation: 0.65, brightness: 0.28)],
            startPoint: .topLeading, endPoint: .bottomTrailing
        )
    }
}
