#import <AppKit/AppKit.h>
#include <gtk/gtk.h>
#include <gdk/macos/gdkmacos.h>

static NSWindow *nativeWindow(GtkWidget *note) {
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(note));
    if (!GDK_IS_MACOS_SURFACE(surface)) return nil;
    return (__bridge NSWindow *)gdk_macos_surface_get_native_window(GDK_MACOS_SURFACE(surface));
}

// GTK can drop the first press on an inactive window. Match only the
// two controls in this prototype using the current GTK layout.
static GtkWidget *controlAt(GtkWidget *note, NSEvent *event) {
    if (!note || !gtk_widget_get_mapped(note)) return NULL;
    NSWindow *window = nativeWindow(note);
    if (!window || event.window != window) return NULL;
    NSPoint p = event.locationInWindow;
    GtkWidget *hit = gtk_widget_pick(note, p.x, NSHeight(window.contentView.bounds) - p.y,
                                     GTK_PICK_DEFAULT);
    for (; hit; hit = gtk_widget_get_parent(hit)) {
        if (!gtk_widget_is_sensitive(hit)) return NULL;
        if (GTK_IS_CHECK_BUTTON(hit) && gtk_widget_has_css_class(hit, "inline-check"))
            return hit;
        if (GTK_IS_BUTTON(hit) && gtk_widget_has_css_class(hit, "prototype-close"))
            return hit;
    }
    return NULL;
}

static gboolean clickControl(gpointer data) {
    GtkWidget *control = GTK_WIDGET(data);
    if (gtk_widget_get_mapped(control) && gtk_widget_is_sensitive(control)) {
        if (GTK_IS_CHECK_BUTTON(control)) {
            GtkCheckButton *check = GTK_CHECK_BUTTON(control);
            gtk_check_button_set_active(check, !gtk_check_button_get_active(check));
        } else {
            g_signal_emit_by_name(control, "clicked");
        }
    }
    return G_SOURCE_REMOVE;
}

// GTK requests activation when opening its display. A passive launch must
// not take the keyboard from the app under the pointer.
@interface StickiesApplication : NSApplication {
    GtkWidget *pressed;
}
@property(nonatomic, assign) GtkWidget *note;
@property(nonatomic) BOOL editingRequested;
@property(nonatomic, strong) NSRunningApplication *previousApp;
- (void)rememberFrontmostApp;
@end

@implementation StickiesApplication
// GDK dequeues events before AppKit dispatch. Consume the whole click and
// run the existing GTK action outside the native event poll.
- (NSEvent *)nextEventMatchingMask:(NSEventMask)mask untilDate:(NSDate *)date
                           inMode:(NSRunLoopMode)mode dequeue:(BOOL)dequeue {
    NSEvent *event = [super nextEventMatchingMask:mask untilDate:date inMode:mode dequeue:dequeue];
    if (!dequeue || !event) return event;
    if (event.type == NSEventTypeLeftMouseDown) {
        g_clear_object(&pressed);
        GtkWidget *target = controlAt(self.note, event);
        if (!target) return event;
        pressed = g_object_ref(target);
        return nil;
    }
    if (pressed && event.type == NSEventTypeLeftMouseDragged) return nil;
    if (pressed && event.type == NSEventTypeLeftMouseUp) {
        if (controlAt(self.note, event) == pressed)
            g_idle_add_full(G_PRIORITY_DEFAULT, clickControl, g_object_ref(pressed), g_object_unref);
        g_clear_object(&pressed);
        return nil;
    }
    return event;
}

- (void)setNote:(GtkWidget *)note {
    g_clear_object(&pressed);
    _note = note;
}

- (void)rememberFrontmostApp {
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && ![front isEqual:NSRunningApplication.currentApplication])
        self.previousApp = front;
}

- (void)activateIgnoringOtherApps:(BOOL)flag {
    if (self.editingRequested) [super activate];
}
- (void)activate {
    if (self.editingRequested) [super activate];
}
@end

void stickies_prepare(void) {
    [[StickiesApplication sharedApplication] setActivationPolicy:NSApplicationActivationPolicyAccessory];
}

@interface EdgePanel : NSPanel
@end

@implementation EdgePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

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
    // An activating click may switch apps before mouseDown reaches the tab.
    if (!gtk_widget_get_mapped(GTK_WIDGET(self.note)))
        [(StickiesApplication *)NSApp rememberFrontmostApp];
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

- (void)mouseDown:(NSEvent *)event {
    // Avoid a button tracking loop while the first keystrokes arrive.
    [self openNote:self];
}

- (void)openNote:(id)sender {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    [app rememberFrontmostApp];
    app.editingRequested = YES;
    [app activate];
    gtk_window_present(self.note);
    [nativeWindow(GTK_WIDGET(self.note)) makeKeyAndOrderFront:nil];
}
@end

// Let GTK finish sizing the window before moving it to the edge.
static gboolean positionNote(GtkWidget *note, GdkFrameClock *clock, gpointer data) {
    NSWindow *window = nativeWindow(note);
    if (!window) return G_SOURCE_REMOVE;
    NSRect tab = edgeFrame(YES);
    [window setFrameOrigin:NSMakePoint(NSMinX(tab) - NSWidth(window.frame) - 6,
                                       floor(NSMidY(tab) - NSHeight(window.frame) / 2))];
    return G_SOURCE_REMOVE;
}

static void onMap(GtkWidget *note, gpointer data) {
    gtk_widget_add_tick_callback(note, positionNote, NULL, NULL);
}

// Escape and the close button both unmap the same GTK window.
static void onUnmap(GtkWidget *note, gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    NSRunningApplication *previous = app.previousApp;
    app.previousApp = nil;
    app.editingRequested = NO;
    if (!app.note || !previous || previous.terminated) return;

    // Leave a different app alone if the user already switched away.
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && ![front isEqual:NSRunningApplication.currentApplication] &&
        ![front isEqual:previous]) return;
    [app yieldActivationToApplication:previous];
    [previous activateWithOptions:0];
}

void stickies_set_note(GtkWindow *note) {
    static NSPanel *panel;
    ((StickiesApplication *)NSApp).note = note ? GTK_WIDGET(note) : NULL;
    if (!note) {
        [panel orderOut:nil];
        panel = nil;
        return;
    }
    // GTK promotes the process when it opens the display.
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    gtk_widget_realize(GTK_WIDGET(note));
    g_signal_connect(note, "map", G_CALLBACK(onMap), NULL);
    g_signal_connect_after(note, "unmap", G_CALLBACK(onUnmap), NULL);
    // Ordering and hover stay passive. A click must activate the editor.
    panel = [[EdgePanel alloc] initWithContentRect:edgeFrame(NO)
                                      styleMask:NSWindowStyleMaskBorderless
                                        backing:NSBackingStoreBuffered defer:NO];
    panel.level = NSFloatingWindowLevel;
    panel.hidesOnDeactivate = NO;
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
