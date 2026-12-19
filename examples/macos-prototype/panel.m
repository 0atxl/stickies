#import <AppKit/AppKit.h>
#include <gtk/gtk.h>
#include <gdk/macos/gdkmacos.h>

// Keep the actual window as small as the hit area. Hover never presents GTK.
static NSRect edgeFrame(BOOL expanded) {
    NSRect screen = NSScreen.screens.firstObject.visibleFrame;
    NSSize size = expanded ? NSMakeSize(28, 96) : NSMakeSize(8, 44);
    return NSMakeRect(NSMaxX(screen) - size.width, floor(NSMidY(screen) - size.height / 2),
                      size.width, size.height);
}

@interface StickiesTab : NSButton
@property(nonatomic, assign) GtkWindow *note;
@property(nonatomic) BOOL expanded;
@end

@implementation StickiesTab
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }

- (void)mouseEntered:(NSEvent *)event {
    if (self.expanded) return;
    self.expanded = YES;
    const char *title = gtk_window_get_title(self.note);
    self.title = title && *title ? [NSString stringWithUTF8String:title] : @"Untitled";
    [self.window setFrame:edgeFrame(YES) display:YES];
}

- (void)mouseExited:(NSEvent *)event {
    if (!self.expanded || NSPointInRect(NSEvent.mouseLocation, self.window.frame)) return;
    self.expanded = NO;
    [self.window setFrame:edgeFrame(NO) display:YES];
}

- (void)drawRect:(NSRect)dirtyRect {
    if (!self.expanded) {
        [[NSColor colorWithWhite:0.37 alpha:0.8] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds, 2, 4)
                                         xRadius:2 yRadius:2] fill];
        return;
    }
    [[NSColor colorWithSRGBRed:1 green:0.91 blue:0.62 alpha:1] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(self.bounds, 0, 1)
                                     xRadius:9 yRadius:9] fill];
    [NSGraphicsContext saveGraphicsState];
    NSAffineTransform *turn = [NSAffineTransform transform];
    [turn translateXBy:NSWidth(self.bounds) yBy:0];
    [turn rotateByDegrees:90];
    [turn concat];
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.alignment = NSTextAlignmentCenter;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    [self.title drawInRect:NSMakeRect(6, 6, NSHeight(self.bounds) - 12, 16)
            withAttributes:@{NSFontAttributeName: [NSFont systemFontOfSize:12 weight:NSFontWeightSemibold],
                             NSForegroundColorAttributeName: NSColor.blackColor,
                             NSParagraphStyleAttributeName: style}];
    [NSGraphicsContext restoreGraphicsState];
}

- (void)openNote:(id)sender {
    [NSApp activate];
    gtk_window_present(self.note);
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(self.note));
    if (!GDK_IS_MACOS_SURFACE(surface)) return;
    NSWindow *window = (__bridge NSWindow *)gdk_macos_surface_get_native_window(
        GDK_MACOS_SURFACE(surface));
    NSRect tab = edgeFrame(YES);
    [window setFrameOrigin:NSMakePoint(NSMinX(tab) - NSWidth(window.frame) - 6,
                                       floor(NSMidY(tab) - NSHeight(window.frame) / 2))];
}
@end

void stickies_set_note(GtkWindow *note) {
    static NSPanel *panel;
    if (!note) {
        [panel orderOut:nil];
        panel = nil;
        return;
    }
    panel = [[NSPanel alloc] initWithContentRect:edgeFrame(NO)
                                      styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                        backing:NSBackingStoreBuffered defer:NO];
    panel.level = NSFloatingWindowLevel;
    panel.hidesOnDeactivate = NO;
    panel.becomesKeyOnlyIfNeeded = YES;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    StickiesTab *tab = [[StickiesTab alloc] initWithFrame:panel.contentView.bounds];
    tab.note = note;
    tab.title = @"Scratch";
    tab.bordered = NO;
    tab.target = tab;
    tab.action = @selector(openNote:);
    [tab addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:tab userInfo:nil]];
    panel.contentView = tab;
    [panel orderFrontRegardless];
}
