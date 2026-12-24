#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <QuartzCore/QuartzCore.h>
#import <ServiceManagement/ServiceManagement.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>
#include <math.h>
#include <signal.h>
#include <gtk/gtk.h>
#include <gdk/macos/gdkmacos.h>

static NSString *const StickiesActivateNotification = @"dev.stickies.Stickies.Activate";

bool stickies_login_enabled(void) {
    return SMAppService.mainAppService.status == SMAppServiceStatusEnabled;
}

// Never re-enable an item disabled in System Settings on a later launch.
bool stickies_set_login(bool enabled) {
    SMAppService *service = SMAppService.mainAppService;
    if (service.status == (enabled ? SMAppServiceStatusEnabled : SMAppServiceStatusNotRegistered))
        return true;
    NSError *error = nil;
    BOOL ok = enabled ? [service registerAndReturnError:&error]
                      : [service unregisterAndReturnError:&error];
    if (!ok) NSLog(@"Stickies could not update Login Items: %@", error);
    return stickies_login_enabled() == enabled;
}

static NSWindow *nativeWindow(GtkWidget *note) {
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(note));
    if (!GDK_IS_MACOS_SURFACE(surface)) return nil;
    return (__bridge NSWindow *)gdk_macos_surface_get_native_window(GDK_MACOS_SURFACE(surface));
}

// Resolve each event against the actual GTK window, including inactive notes.
static GtkWidget *eventWindow(GtkWidget *edge, NSWindow *window) {
    if (!edge || !window) return NULL;
    GtkApplication *app = gtk_window_get_application(GTK_WINDOW(edge));
    if (!app) return NULL;
    for (GList *w = gtk_application_get_windows(app); w; w = w->next) {
        GtkWidget *widget = GTK_WIDGET(w->data);
        if (gtk_widget_get_mapped(widget) && nativeWindow(widget) == window)
            return widget;
    }
    return NULL;
}

static GtkWidget *controlAt(GtkWidget *edge, NSEvent *event) {
    NSWindow *window = event.window;
    GtkWidget *root = eventWindow(edge, window);
    if (!root) return NULL;
    NSView *content = window.contentView;
    NSPoint p = [content convertPoint:event.locationInWindow fromView:nil];
    if (!content.isFlipped) p.y = NSHeight(content.bounds) - p.y;
    GtkWidget *hit = gtk_widget_pick(root, p.x, p.y, GTK_PICK_DEFAULT);
    if (gtk_widget_has_css_class(root, "management")) {
        // Match the row across its title, snippet and padding on both press and release.
        GtkWidget *row = hit ? gtk_widget_get_ancestor(hit, GTK_TYPE_LIST_BOX_ROW) : NULL;
        GtkWidget *list = row ? gtk_widget_get_parent(row) : NULL;
        if (GTK_IS_LIST_BOX(list) && gtk_widget_has_css_class(list, "note-list") &&
            gtk_widget_is_sensitive(row) && gtk_list_box_row_get_selectable(GTK_LIST_BOX_ROW(row)))
            return row;
        return NULL;
    }
    if (!gtk_widget_has_css_class(root, "note-window")) return NULL;
    GtkWidget *view = hit ? gtk_widget_get_ancestor(hit, GTK_TYPE_TEXT_VIEW) : NULL;
    for (; hit; hit = gtk_widget_get_parent(hit)) {
        if (!gtk_widget_is_sensitive(hit)) return NULL;
        if (gtk_widget_has_css_class(hit, "prototype-resize") ||
            gtk_widget_has_css_class(hit, "note-drag-handle")) return hit;
        if (GTK_IS_CHECK_BUTTON(hit) && gtk_widget_has_css_class(hit, "inline-check"))
            return hit;
        if (GTK_IS_BUTTON(hit)) {
            if (gtk_widget_has_css_class(hit, "prototype-close")) return hit;
            for (GtkWidget *parent = gtk_widget_get_parent(hit); parent;
                 parent = gtk_widget_get_parent(parent))
                if (gtk_widget_has_css_class(parent, "note-footer")) return hit;
        }
    }
    // Include the vertical gap around the closest checkbox without widening
    // the target into the text. Press and release use the same live layout.
    if (view) {
        for (int distance = 1; distance <= 5; distance++) {
            for (int side = -1; side <= 1; side += 2) {
                GtkWidget *nearby = gtk_widget_pick(root, p.x, p.y + side * distance, GTK_PICK_DEFAULT);
                if (!nearby) continue;
                GtkWidget *check = gtk_widget_get_ancestor(nearby, GTK_TYPE_CHECK_BUTTON);
                if (check && gtk_widget_has_css_class(check, "inline-check") &&
                    gtk_widget_is_sensitive(check) && gtk_widget_is_ancestor(check, view))
                    return check;
            }
        }
    }
    return NULL;
}

static gboolean clickControl(gpointer data) {
    GtkWidget *control = GTK_WIDGET(data);
    if (gtk_widget_get_mapped(control) && gtk_widget_is_sensitive(control)) {
        if (GTK_IS_LIST_BOX_ROW(control)) {
            GtkListBox *list = GTK_LIST_BOX(gtk_widget_get_parent(control));
            GtkListBoxRow *row = GTK_LIST_BOX_ROW(control);
            if (gtk_list_box_get_selected_row(list) == row)
                gtk_widget_activate(control); // A draft can cover the selected preview.
            else
                gtk_list_box_select_row(list, row);
            if (gtk_widget_get_mapped(control)) gtk_widget_grab_focus(control);
        } else if (GTK_IS_CHECK_BUTTON(control)) {
            GtkCheckButton *check = GTK_CHECK_BUTTON(control);
            gtk_check_button_set_active(check, !gtk_check_button_get_active(check));
        } else {
            g_signal_emit_by_name(control, "clicked");
        }
    }
    return G_SOURCE_REMOVE;
}

static NSSize minimumNote, maximumNote;
static BOOL queueGridPress(NSEvent *event);
static void saveFrame(GtkWidget *widget, gpointer data);
static gboolean positionWindow(GtkWidget *widget, GdkFrameClock *clock, gpointer data);
static void refreshStripGeometry(void);

static const CGFloat depth = 22;
static const CGFloat expandedThickness = 34, endPad = 8;
static const CGFloat barWindowThickness = 16, barEndPad = 6;
static const CGFloat tagWindowThickness = 22, tagEndPad = 6;
static const CGFloat classicMaxLength = 72, classicGap = 3, classicInset = 4;
static const CGFloat stackedMaxLength = 84, stackedGap = -6, stackInset = 18;
static const CGFloat groupGap = 6;
static const CGFloat toastPad = 8;
static NSRectEdge dockEdge = NSMaxXEdge;
static CGFloat markerOffset = 0.5;

typedef NS_ENUM(NSInteger, StripLook) {
    LookPlayfulClean,
    LookPlayfulWavy,
    LookPaper,
    LookMinimalLight,
    LookMinimalDark,
    LookNotebook,
};

static CGImageRef edgeIconMasks[6];

void stickies_set_icon(int slot, const uint8_t *alpha, int size) {
    if (slot < 0 || slot >= 6 || !alpha || size <= 0) return;
    CFIndex bytes = (CFIndex)size * (CFIndex)size;
    // Copy into CFData so the CGImage owns its pixels after Rust frees the buffer.
    CFDataRef data = CFDataCreate(kCFAllocatorDefault, alpha, bytes);
    if (!data) return;
    CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
    CFRelease(data);
    if (!provider) return;
    CGImageRef image = CGImageCreate((size_t)size, (size_t)size, 8, 8, (size_t)size, NULL,
                                     (CGBitmapInfo)kCGImageAlphaOnly, provider, NULL, true,
                                     kCGRenderingIntentDefault);
    CGDataProviderRelease(provider);
    if (!image) return;
    if (edgeIconMasks[slot]) CGImageRelease(edgeIconMasks[slot]);
    edgeIconMasks[slot] = image;
}

static NSColor *srgb(CGFloat r, CGFloat g, CGFloat b, CGFloat a) {
    return [NSColor colorWithSRGBRed:r green:g blue:b alpha:a];
}

static NSColor *colorFromArray(NSArray<NSNumber *> *rgb, NSColor *fallback) {
    if (![rgb isKindOfClass:NSArray.class] || rgb.count < 3) return fallback;
    return srgb(rgb[0].doubleValue, rgb[1].doubleValue, rgb[2].doubleValue, 1.0);
}

static StripLook lookFromModel(NSDictionary *model) {
    NSString *theme = model[@"theme"];
    if ([theme isEqualToString:@"playful-clean"]) return LookPlayfulClean;
    if ([theme isEqualToString:@"playful-wavy"]) return LookPlayfulWavy;
    if ([theme isEqualToString:@"paper"]) return LookPaper;
    if ([theme isEqualToString:@"minimal-dark"]) return LookMinimalDark;
    if ([theme isEqualToString:@"minimal-light"]) return LookMinimalLight;
    if ([theme isEqualToString:@"notebook"]) return LookNotebook;
    return [model[@"wavy"] boolValue] ? LookPlayfulWavy : LookPlayfulClean;
}

static NSFont *stripInterFont(CGFloat size, NSFontWeight weight) {
    NSFontDescriptor *desc = [NSFontDescriptor fontDescriptorWithFontAttributes:@{
        NSFontFamilyAttribute: @"Inter",
        NSFontTraitsAttribute: @{NSFontWeightTrait: @(weight)},
    }];
    NSFont *inter = [NSFont fontWithDescriptor:desc size:size];
    return (inter && [inter.familyName isEqualToString:@"Inter"])
               ? inter
               : [NSFont systemFontOfSize:size weight:weight];
}

static NSFont *stripTabFont(void) {
    static NSFont *cached = nil;
    if (!cached) cached = stripInterFont(10, NSFontWeightSemibold);
    return cached;
}

static BOOL horizontalStrip(void) {
    return dockEdge == NSMinYEdge || dockEdge == NSMaxYEdge;
}

static NSScreen *stripScreen(void) {
    return NSScreen.screens.firstObject ?: NSScreen.mainScreen;
}

static NSRect screenWorkRect(NSScreen *screen) {
    if (!screen) return NSMakeRect(0, 0, 1280, 800);
    NSRect work = screen.visibleFrame;
    CGFloat safeTop = NSMaxY(screen.frame) - screen.safeAreaInsets.top;
    if (NSMaxY(work) > safeTop)
        work.size.height = MAX(0, safeTop - NSMinY(work));
    return work;
}

static NSWindowCollectionBehavior stripCollectionBehavior(BOOL hideFullscreen) {
    NSWindowCollectionBehavior behavior =
        NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorStationary |
        NSWindowCollectionBehaviorIgnoresCycle;
    if (!hideFullscreen) behavior |= NSWindowCollectionBehaviorFullScreenAuxiliary;
    return behavior;
}

static NSRect noteArea(NSScreen *screen, BOOL docked) {
    NSRect work = screenWorkRect(screen ?: stripScreen());
    if (!docked) return work;
    NSRect stripArea, available;
    NSDivideRect(work, &stripArea, &available, depth + 6, dockEdge);
    return available;
}

static NSSize boundedNoteSize(NSSize size, NSScreen *screen, BOOL docked) {
    NSScreen *resolved = screen ?: stripScreen();
    NSRect frame = resolved ? resolved.frame : NSMakeRect(0, 0, 1280, 800);
    NSRect work = noteArea(resolved, docked);
    CGFloat maxW = MIN(maximumNote.width, MIN(NSWidth(frame) - 48, NSWidth(work)));
    CGFloat maxH = MIN(maximumNote.height, MIN(NSHeight(frame) - 48, NSHeight(work)));
    return NSMakeSize(MAX(minimumNote.width, MIN(maxW, size.width)),
                      MAX(minimumNote.height, MIN(maxH, size.height)));
}

// Use screen coordinates because the window itself can move during a resize.
static void dragNote(GtkWidget *grip, GtkWidget *edge, NSRect start, NSPoint origin) {
    if (!gtk_widget_get_mapped(grip)) return;
    GtkWidget *note = GTK_WIDGET(gtk_widget_get_root(grip));
    NSWindow *window = nativeWindow(note);
    if (!window) return;
    NSPoint point = NSEvent.mouseLocation;
    CGFloat dx = round(point.x - origin.x), dy = round(point.y - origin.y);
    NSScreen *screen = window.screen ?: stripScreen();
    NSRect work = noteArea(screen, note == edge);
    if (gtk_widget_has_css_class(grip, "note-drag-handle")) {
        // Keep the title grip reachable on the current display.
        CGFloat x = MIN(NSMaxX(work) - NSWidth(start) / 2 - 20,
                        MAX(NSMinX(work) - NSWidth(start) / 2 + 20, NSMinX(start) + dx));
        CGFloat top = MIN(NSMaxY(work), MAX(NSMinY(work) + 28, NSMaxY(start) + dy));
        [window setFrameOrigin:NSMakePoint(x, top - NSHeight(start))];
        return;
    }
    BOOL leftGrip = note == edge && (dockEdge == NSMaxXEdge || dockEdge == NSMinYEdge);
    BOOL topGrip = note == edge && dockEdge == NSMinYEdge;
    NSSize size = NSMakeSize(NSWidth(start) + (leftGrip ? -dx : dx),
                             NSHeight(start) + (topGrip ? dy : -dy));
    size = boundedNoteSize(size, screen, note == edge);
    CGFloat maxW = leftGrip
                       ? (dockEdge == NSMinYEdge
                              ? MAX(NSWidth(start), NSMaxX(start) - NSMinX(work))
                              : NSWidth(work))
                       : MAX(NSWidth(start), NSMaxX(work) - NSMinX(start));
    size.width = MAX(minimumNote.width, MIN(size.width, maxW));
    CGFloat width = size.width, height = size.height;
    CGFloat x = leftGrip
                    ? (dockEdge == NSMinYEdge ? NSMaxX(start) - width : NSMaxX(work) - width)
                    : NSMinX(start);
    CGFloat y = topGrip ? NSMinY(work) : MAX(NSMinY(work), NSMaxY(start) - height);
    NSRect frame = NSMakeRect(x, y, width, height);
    if (NSEqualRects(frame, window.frame)) return;
    gtk_window_set_default_size(GTK_WINDOW(note), (int)width, (int)height);
    [window setFrame:frame display:NO];
}

static void edgeShadowOffset(BOOL activePaper, CGFloat *dx, CGFloat *dy) {
    switch (dockEdge) {
        case NSMaxXEdge: *dx = -2; *dy = activePaper ? 3 : 2; break;
        case NSMinXEdge: *dx = 2; *dy = activePaper ? 3 : 2; break;
        case NSMaxYEdge: *dx = 0; *dy = activePaper ? 3 : 2; break;
        case NSMinYEdge: *dx = 0; *dy = activePaper ? -3 : -2; break;
    }
}

// CoreGraphics shadow Y always points up, even inside a flipped NSView.
static void applyCSSShadow(CGContextRef ctx, CGFloat cssDx, CGFloat cssDy, CGFloat blur,
                           NSColor *color) {
    CGContextSetShadowWithColor(ctx, CGSizeMake(cssDx, -cssDy), blur, color.CGColor);
}

static CGPathRef createTabPath(NSRect rect, CGFloat radius, BOOL closed, CGFloat strokeInset) {
    CGFloat minX = NSMinX(rect), maxX = NSMaxX(rect);
    CGFloat minY = NSMinY(rect), maxY = NSMaxY(rect);
    switch (dockEdge) {
        case NSMaxXEdge:
            minX += strokeInset; minY += strokeInset; maxY -= strokeInset;
            break;
        case NSMinXEdge:
            maxX -= strokeInset; minY += strokeInset; maxY -= strokeInset;
            break;
        case NSMaxYEdge:
            minX += strokeInset; maxX -= strokeInset; maxY -= strokeInset;
            break;
        case NSMinYEdge:
            minX += strokeInset; maxX -= strokeInset; minY += strokeInset;
            break;
    }
    CGFloat r = MAX(0, MIN(radius - strokeInset, MIN(maxX - minX, maxY - minY) / 2.0));
    CGMutablePathRef path = CGPathCreateMutable();
    switch (dockEdge) {
        case NSMaxXEdge:
            // Screen edge is maxX; round top-left and bottom-left.
            CGPathMoveToPoint(path, NULL, maxX, minY);
            CGPathAddArcToPoint(path, NULL, minX, minY, minX, maxY, r);
            CGPathAddArcToPoint(path, NULL, minX, maxY, maxX, maxY, r);
            CGPathAddLineToPoint(path, NULL, maxX, maxY);
            break;
        case NSMinXEdge:
            // Screen edge is minX; round top-right and bottom-right.
            CGPathMoveToPoint(path, NULL, minX, minY);
            CGPathAddArcToPoint(path, NULL, maxX, minY, maxX, maxY, r);
            CGPathAddArcToPoint(path, NULL, maxX, maxY, minX, maxY, r);
            CGPathAddLineToPoint(path, NULL, minX, maxY);
            break;
        case NSMaxYEdge:
            // Screen edge is minY (top in flipped view); round bottom-left and bottom-right.
            CGPathMoveToPoint(path, NULL, maxX, minY);
            CGPathAddArcToPoint(path, NULL, maxX, maxY, minX, maxY, r);
            CGPathAddArcToPoint(path, NULL, minX, maxY, minX, minY, r);
            CGPathAddLineToPoint(path, NULL, minX, minY);
            break;
        case NSMinYEdge:
            // Screen edge is maxY (bottom in flipped view); round top-left and top-right.
            CGPathMoveToPoint(path, NULL, minX, maxY);
            CGPathAddArcToPoint(path, NULL, minX, minY, maxX, minY, r);
            CGPathAddArcToPoint(path, NULL, maxX, minY, maxX, maxY, r);
            CGPathAddLineToPoint(path, NULL, maxX, maxY);
            break;
    }
    if (closed) CGPathCloseSubpath(path);
    return path;
}

static void drawIconMask(CGContextRef ctx, CGImageRef mask, NSRect rect, NSColor *tint) {
    if (!mask) return;
    CGContextSaveGState(ctx);
    // Flip local Y inside the flipped NSView so the mask draws upright.
    CGContextTranslateCTM(ctx, NSMinX(rect), NSMaxY(rect));
    CGContextScaleCTM(ctx, 1, -1);
    CGRect local = CGRectMake(0, 0, NSWidth(rect), NSHeight(rect));
    CGContextClipToMask(ctx, local, mask);
    CGContextSetFillColorWithColor(ctx, tint.CGColor);
    CGContextFillRect(ctx, local);
    CGContextRestoreGState(ctx);
}

static NSSize toastSizeForView(NSString *message, NSString *buttonTitle) {
    NSDictionary *labelAttrs = @{NSFontAttributeName: stripInterFont(12, NSFontWeightRegular)};
    NSDictionary *btnAttrs = @{NSFontAttributeName: stripInterFont(12, NSFontWeightMedium)};
    CGFloat labelW = ceil([message sizeWithAttributes:labelAttrs].width);
    CGFloat btnW = ceil([buttonTitle sizeWithAttributes:btnAttrs].width) + 12;
    CGFloat cardW = 8 + labelW + 10 + btnW + 8;
    CGFloat cardH = 4 + 22 + 4;
    return NSMakeSize(cardW + toastPad * 2, cardH + toastPad * 2);
}

static gboolean runCommand(gpointer data);
static void activateNoteAction(const char *name, GVariant *parameter);

@interface UndoToastView : NSView {
    BOOL hovering;
    BOOL pressed;
    NSTrackingArea *tracking;
}
@property(nonatomic) StripLook look;
@property(nonatomic) uint64_t noteID;
@property(nonatomic) NSRect buttonRect;
@property(nonatomic, copy) void (^onUndo)(uint64_t noteID);
@end

@implementation UndoToastView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }

- (instancetype)initWithFrame:(NSRect)frame look:(StripLook)look noteID:(uint64_t)noteID {
    self = [super initWithFrame:frame];
    if (self) {
        _look = look;
        _noteID = noteID;
    }
    return self;
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (tracking) [self removeTrackingArea:tracking];
    tracking = [[NSTrackingArea alloc]
        initWithRect:self.bounds
             options:NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways
               owner:self
            userInfo:nil];
    [self addTrackingArea:tracking];
}

- (void)mouseMoved:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    BOOL inside = NSPointInRect(p, self.buttonRect);
    if (hovering != inside) {
        hovering = inside;
        self.needsDisplay = YES;
    }
}

- (void)mouseExited:(NSEvent *)event {
    if (hovering || pressed) {
        hovering = NO;
        pressed = NO;
        self.needsDisplay = YES;
    }
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    if (NSPointInRect(p, self.buttonRect)) {
        pressed = YES;
        self.needsDisplay = YES;
    }
}

- (void)mouseUp:(NSEvent *)event {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    BOOL fire = pressed && NSPointInRect(p, self.buttonRect);
    pressed = NO;
    hovering = NSPointInRect(p, self.buttonRect);
    self.needsDisplay = YES;
    if (fire && self.onUndo) self.onUndo(self.noteID);
}

- (void)drawRect:(NSRect)dirtyRect {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    NSColor *fill, *ink, *border, *buttonInk, *shadowColor;
    CGFloat borderWidth = 1.0, shadowDx = 0, shadowDy = 2, shadowBlur = 6;
    switch (self.look) {
        case LookPlayfulClean:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.125, 0.161, 0.137, 1);
            border = srgb(0.902, 0.882, 0.898, 1);
            buttonInk = ink;
            shadowColor = srgb(0, 0, 0, 0.18);
            break;
        case LookPlayfulWavy:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.125, 0.161, 0.137, 1);
            border = ink;
            buttonInk = ink;
            borderWidth = 1.5;
            shadowDx = 2; shadowDy = 2; shadowBlur = 0;
            shadowColor = srgb(0.078, 0.094, 0.082, 0.64);
            break;
        case LookPaper:
            fill = srgb(0.980, 0.957, 0.894, 1);
            ink = srgb(0.188, 0.161, 0.133, 1);
            border = srgb(0.855, 0.831, 0.773, 1);
            buttonInk = ink;
            shadowColor = srgb(0, 0, 0, 0.18);
            break;
        case LookMinimalLight:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.145, 0.173, 0.204, 1);
            border = srgb(0.851, 0.878, 0.910, 1);
            buttonInk = ink;
            shadowColor = srgb(0, 0, 0, 0.18);
            break;
        case LookMinimalDark:
            fill = srgb(0.149, 0.165, 0.200, 1);
            ink = srgb(0.929, 0.941, 0.957, 1);
            border = srgb(0.239, 0.263, 0.314, 1);
            buttonInk = ink;
            shadowBlur = 8;
            shadowColor = srgb(0, 0, 0, 0.40);
            break;
        case LookNotebook:
            fill = srgb(0.984, 0.973, 0.945, 1);
            ink = srgb(0.165, 0.141, 0.125, 1);
            border = srgb(0.773, 0.749, 0.706, 1);
            buttonInk = srgb(0.173, 0.310, 0.620, 1);
            shadowColor = srgb(0, 0, 0, 0.18);
            break;
    }
    NSRect card = NSInsetRect(self.bounds, toastPad, toastPad);
    NSBezierPath *cardPath = [NSBezierPath bezierPathWithRoundedRect:card xRadius:8 yRadius:8];
    CGContextSaveGState(ctx);
    applyCSSShadow(ctx, shadowDx, shadowDy, shadowBlur, shadowColor);
    [fill setFill];
    [cardPath fill];
    CGContextRestoreGState(ctx);

    NSRect strokeRect = NSInsetRect(card, borderWidth / 2.0, borderWidth / 2.0);
    NSBezierPath *borderPath = [NSBezierPath bezierPathWithRoundedRect:strokeRect
                                                               xRadius:MAX(0, 8 - borderWidth / 2.0)
                                                               yRadius:MAX(0, 8 - borderWidth / 2.0)];
    borderPath.lineWidth = borderWidth;
    [border setStroke];
    [borderPath stroke];

    NSDictionary *labelAttrs = @{
        NSFontAttributeName: stripInterFont(12, NSFontWeightRegular),
        NSForegroundColorAttributeName: ink,
    };
    NSDictionary *btnAttrs = @{
        NSFontAttributeName: stripInterFont(12, NSFontWeightMedium),
        NSForegroundColorAttributeName: buttonInk,
    };
    NSSize labelSize = [@"Note deleted" sizeWithAttributes:labelAttrs];
    NSSize btnSize = [@"Undo" sizeWithAttributes:btnAttrs];
    CGFloat textY = floor(NSMidY(card) - labelSize.height / 2.0);
    [@"Note deleted" drawAtPoint:NSMakePoint(NSMinX(card) + 8, textY) withAttributes:labelAttrs];

    CGFloat btnW = ceil(btnSize.width) + 12;
    NSRect btnRect = NSMakeRect(NSMaxX(card) - 8 - btnW, NSMinY(card) + 4, btnW, 22);
    self.buttonRect = btnRect;
    if (hovering || pressed) {
        [[ink colorWithAlphaComponent:pressed ? 0.14 : 0.08] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:btnRect xRadius:5 yRadius:5] fill];
    }
    CGFloat btnY = floor(NSMidY(btnRect) - btnSize.height / 2.0);
    [@"Undo" drawAtPoint:NSMakePoint(floor(NSMidX(btnRect) - btnSize.width / 2.0), btnY)
          withAttributes:btnAttrs];
}
@end

static NSAppleEventManagerSuspensionID pendingQuit;

static void cancelQuitReply(NSAppleEventDescriptor *reply) {
    if (reply.descriptorType != typeNull)
        [reply setParamDescriptor:[NSAppleEventDescriptor descriptorWithInt32:userCanceledErr]
                       forKeyword:keyErrorNumber];
}

void stickies_reply_to_quit(bool accepted) {
    if (!pendingQuit) return;
    NSAppleEventManager *manager = NSAppleEventManager.sharedAppleEventManager;
    NSAppleEventManagerSuspensionID request = pendingQuit;
    pendingQuit = NULL;
    if (!accepted) cancelQuitReply([manager replyAppleEventForSuspensionID:request]);
    [manager resumeWithSuspensionID:request];
}
static const EventHotKeyID newNoteKey = {'Stky', 1};

static OSStatus hotKeyPressed(EventHandlerCallRef handler, EventRef event, void *context) {
    EventHotKeyID key;
    if (GetEventParameter(event, kEventParamDirectObject, typeEventHotKeyID, NULL,
                          sizeof(key), NULL, &key) != noErr ||
        key.signature != newNoteKey.signature || key.id != newNoteKey.id)
        return eventNotHandledErr;
    g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, "new", NULL);
    return noErr;
}

// GTK requests activation when opening its display. A passive launch must
// not take the keyboard from the app under the pointer.
@interface StickiesApplication : NSApplication {
    NSStatusItem *statusItem;
    EventHotKeyRef hotKey;
    EventHandlerRef hotKeyHandler;
    dispatch_source_t signalSources[3];
    GtkWidget *pressed;
    BOOL dragging;
    BOOL gridPressed;
    NSRect dragFrame;
    NSPoint dragOrigin;
}
@property(nonatomic, assign) GtkWidget *note;
@property(nonatomic) BOOL editingRequested;
@property(nonatomic) BOOL preparing;
@property(nonatomic, strong) NSRunningApplication *previousApp;
- (void)installMenu;
- (void)removeMenu;
- (void)rememberFrontmostApp;
- (void)focusEditorWindow:(NSWindow *)window;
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
        gridPressed = queueGridPress(event);
        if (gridPressed) return nil;
        GtkWidget *target = controlAt(self.note, event);
        if (!target) {
            // A click back into an open editor bypasses the strip.
            if ((!self.active || !event.window.isKeyWindow) && eventWindow(self.note, event.window)) {
                [self rememberFrontmostApp];
                [self focusEditorWindow:event.window];
            }
            return event;
        }
        pressed = g_object_ref(target);
        dragging = gtk_widget_has_css_class(target, "prototype-resize") ||
                   gtk_widget_has_css_class(target, "note-drag-handle");
        if (dragging) {
            dragFrame = event.window.frame;
            dragOrigin = [event.window convertPointToScreen:event.locationInWindow];
        }
        if ((!self.active || !event.window.isKeyWindow) &&
            !gtk_widget_has_css_class(target, "prototype-close")) {
            [self rememberFrontmostApp];
            [self focusEditorWindow:event.window];
        }
        return nil;
    }
    if (gridPressed && event.type == NSEventTypeLeftMouseUp) {
        gridPressed = NO;
        return nil;
    }
    if (pressed && event.type == NSEventTypeLeftMouseDragged) {
        if (dragging) dragNote(pressed, self.note, dragFrame, dragOrigin);
        return nil;
    }
    if (pressed && event.type == NSEventTypeLeftMouseUp) {
        if (dragging) {
            dragNote(pressed, self.note, dragFrame, dragOrigin);
            if (gtk_widget_get_mapped(pressed))
                saveFrame(GTK_WIDGET(gtk_widget_get_root(pressed)), NULL);
        } else if (controlAt(self.note, event) == pressed)
            g_idle_add_full(G_PRIORITY_DEFAULT, clickControl, g_object_ref(pressed), g_object_unref);
        dragging = NO;
        g_clear_object(&pressed);
        return nil;
    }
    return event;
}

- (void)chooseCommand:(NSMenuItem *)item {
    // Let AppKit finish tracking the menu before GTK presents a window.
    g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, g_strdup([item.representedObject UTF8String]), g_free);
}

// GTK's Mac delegate returns NSTerminateCancel even when app.quit succeeds.
// Let GTK save outside the AppKit event poll and reply after shutdown.
- (void)handleQuitEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)reply {
    if (self.note && !pendingQuit) {
        pendingQuit = [NSAppleEventManager.sharedAppleEventManager suspendCurrentAppleEvent];
        if (pendingQuit) {
            g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, "quit", NULL);
            // AppKit can deliver quit inside GTK's native wait. With the note
            // hidden, the next event could be the editor's inactivity timer.
            g_main_context_wakeup(NULL);
            return;
        }
    }
    cancelQuitReply(reply);
}

- (void)installMenu {
    [NSAppleEventManager.sharedAppleEventManager setEventHandler:self
        andSelector:@selector(handleQuitEvent:withReplyEvent:)
        forEventClass:kCoreEventClass andEventID:kAEQuitApplication];

    EventTypeSpec press = {kEventClassKeyboard, kEventHotKeyPressed};
    OSStatus result = InstallApplicationEventHandler(hotKeyPressed, 1, &press, NULL, &hotKeyHandler);
    if (result == noErr)
        result = RegisterEventHotKey(kVK_ANSI_N, cmdKey | optionKey, newNoteKey,
                                     GetApplicationEventTarget(), 0, &hotKey);

    NSMenu *menu = [[NSMenu alloc] initWithTitle:@"Stickies"];
    NSMenuItem *create = [menu addItemWithTitle:@"New Note" action:@selector(chooseCommand:)
                                  keyEquivalent:result == noErr ? @"n" : @""];
    create.target = self;
    create.representedObject = @"new";
    create.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
    if (result != noErr) {
        NSLog(@"Stickies could not register Option-Command-N (%d)", (int)result);
        [menu addItemWithTitle:@"⌥⌘N unavailable" action:NULL keyEquivalent:@""];
    }
    NSMenuItem *all = [menu addItemWithTitle:@"All Notes" action:@selector(chooseCommand:) keyEquivalent:@""];
    all.target = self;
    all.representedObject = @"all";
    [menu addItem:NSMenuItem.separatorItem];
    NSMenuItem *settings = [menu addItemWithTitle:@"Settings…" action:@selector(chooseCommand:) keyEquivalent:@""];
    settings.target = self;
    settings.representedObject = @"settings";
    [menu addItem:NSMenuItem.separatorItem];
    NSMenuItem *quit = [menu addItemWithTitle:@"Quit Stickies" action:@selector(chooseCommand:) keyEquivalent:@"q"];
    quit.target = self;
    quit.representedObject = @"quit";

    statusItem = [NSStatusBar.systemStatusBar statusItemWithLength:NSSquareStatusItemLength];
    statusItem.button.image = [NSImage imageWithSystemSymbolName:@"note.text"
                                       accessibilityDescription:@"Stickies"];
    statusItem.button.toolTip = @"Stickies";
    statusItem.menu = menu;
    [NSNotificationCenter.defaultCenter addObserver:self
                                           selector:@selector(applicationResignedActive:)
                                               name:NSApplicationDidResignActiveNotification
                                             object:self];
    [NSNotificationCenter.defaultCenter addObserver:self
                                           selector:@selector(screenParametersChanged:)
                                               name:NSApplicationDidChangeScreenParametersNotification
                                             object:nil];
    [NSDistributedNotificationCenter.defaultCenter addObserver:self
                                                      selector:@selector(handleExternalActivate:)
                                                          name:StickiesActivateNotification
                                                        object:nil];
    const int signals[3] = {SIGTERM, SIGINT, SIGHUP};
    for (int i = 0; i < 3; i++) {
        signal(signals[i], SIG_IGN);
        dispatch_source_t source = dispatch_source_create(
            DISPATCH_SOURCE_TYPE_SIGNAL, (uintptr_t)signals[i], 0, dispatch_get_main_queue());
        if (source) {
            dispatch_source_set_event_handler(source, ^{
                g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, "quit", NULL);
                g_main_context_wakeup(NULL);
            });
            dispatch_resume(source);
            signalSources[i] = source;
        }
    }
}

- (void)applicationResignedActive:(NSNotification *)notification {
    g_clear_object(&pressed);
    dragging = NO;
    gridPressed = NO;
}

- (void)handleExternalActivate:(NSNotification *)notification {
    g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, "all", NULL);
    g_main_context_wakeup(NULL);
}

- (void)screenParametersChanged:(NSNotification *)notification {
    refreshStripGeometry();
    if (!self.note) return;
    if (gtk_widget_get_mapped(self.note))
        positionWindow(self.note, NULL, NULL);
    GtkApplication *application = gtk_window_get_application(GTK_WINDOW(self.note));
    if (!application) return;
    for (GList *w = gtk_application_get_windows(application); w; w = w->next) {
        GtkWidget *widget = GTK_WIDGET(w->data);
        if (widget == self.note || !gtk_widget_get_mapped(widget)) continue;
        NSWindow *window = nativeWindow(widget);
        if (!window || [window isMiniaturized]) continue;
        NSRect work = noteArea(window.screen ?: stripScreen(), NO);
        NSRect frame = window.frame;
        CGFloat width = MIN(NSWidth(frame), NSWidth(work));
        CGFloat height = MIN(NSHeight(frame), NSHeight(work));
        CGFloat x = MAX(NSMinX(work), MIN(NSMinX(frame), NSMaxX(work) - width));
        CGFloat y = MIN(NSMaxY(work) - height, MAX(NSMinY(frame), NSMinY(work)));
        NSRect clamped = NSMakeRect(x, y, width, height);
        if (!NSEqualRects(clamped, frame)) {
            if (width != NSWidth(frame) || height != NSHeight(frame))
                gtk_window_set_default_size(GTK_WINDOW(widget), (int)width, (int)height);
            [window setFrame:clamped display:NO];
        }
    }
}

- (void)removeMenu {
    for (int i = 0; i < 3; i++) {
        if (signalSources[i]) {
            dispatch_source_cancel(signalSources[i]);
            signalSources[i] = nil;
        }
    }
    [NSDistributedNotificationCenter.defaultCenter removeObserver:self
                                                             name:StickiesActivateNotification
                                                           object:nil];
    [NSNotificationCenter.defaultCenter removeObserver:self
                                                  name:NSApplicationDidChangeScreenParametersNotification
                                                object:nil];
    [NSNotificationCenter.defaultCenter removeObserver:self
                                                  name:NSApplicationDidResignActiveNotification
                                                object:self];
    [NSAppleEventManager.sharedAppleEventManager removeEventHandlerForEventClass:kCoreEventClass
        andEventID:kAEQuitApplication];
    if (hotKey) UnregisterEventHotKey(hotKey);
    if (hotKeyHandler) RemoveEventHandler(hotKeyHandler);
    [NSStatusBar.systemStatusBar removeStatusItem:statusItem];
    statusItem = nil;
}

- (void)setNote:(GtkWidget *)note {
    g_clear_object(&pressed);
    dragging = NO;
    gridPressed = NO;
    _note = note;
}

- (void)rememberFrontmostApp {
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && ![front isEqual:NSRunningApplication.currentApplication])
        self.previousApp = front;
}

// Wait for GTK to present a real window before asking AppKit for the keyboard.
- (void)focusEditorWindow:(NSWindow *)window {
    if (!window || self.preparing) return;
    self.editingRequested = YES;
    [window makeKeyAndOrderFront:nil];
    [self activate];
}

- (void)activateIgnoringOtherApps:(BOOL)flag {
    if (self.editingRequested) [super activate];
}
- (void)activate {
    if (self.editingRequested) [super activate];
}
@end

void stickies_prepare(int minWidth, int minHeight, int maxWidth, int maxHeight) {
    minimumNote = NSMakeSize(minWidth, minHeight);
    maximumNote = NSMakeSize(maxWidth, maxHeight);
    [[StickiesApplication sharedApplication] setActivationPolicy:NSApplicationActivationPolicyAccessory];
}

@interface EdgePanel : NSPanel
@end

@implementation EdgePanel
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface StickiesStrip : NSView
@property(nonatomic, copy) NSDictionary *model;
@property(nonatomic) BOOL expanded;
@property(nonatomic) BOOL targetExpanded;
@property(nonatomic) CGFloat stripProgress;
@property(nonatomic) BOOL stripAnimating;
@property(nonatomic) CGFloat animFrom;
@property(nonatomic) CGFloat animTo;
@property(nonatomic) CFTimeInterval animStart;
@property(nonatomic) CFTimeInterval animDuration;
@property(nonatomic) CFTimeInterval lastTick;
@property(nonatomic, strong) CADisplayLink *displayLink;
@property(nonatomic, strong) NSMutableArray<NSNumber *> *hoverValues;
@property(nonatomic) NSInteger frontTab;
@property(nonatomic, strong) NSTimer *revealTimer;
@property(nonatomic, strong) NSTimer *hideTimer;
@property(nonatomic) BOOL deferredHide;
@property(nonatomic) BOOL suppressRevealUntilSettled;
@property(nonatomic) NSInteger hovered;
@property(nonatomic) CGFloat hoverPosition;
@property(nonatomic) CGFloat cachedHorizWidth;
@property(nonatomic) NSInteger cachedHorizCount;
@property(nonatomic) CGFloat cachedHorizAvail;
@property(nonatomic, strong) NSTrackingArea *trackingArea;
@property(nonatomic, strong) EdgePanel *toast;
@property(nonatomic, strong) EdgePanel *fadingToast;
@property(nonatomic, strong) NSTimer *expiry;
@property(nonatomic) uint64_t deletedID;
- (CGFloat)tabLength;
- (CGFloat)toolsStart;
- (CGFloat)currentEndPad;
- (NSRect)targetFrameForExpanded:(BOOL)expanded;
- (BOOL)pointerInHitRect;
- (void)syncHoverCount;
- (void)hideUndo;
- (void)showUndo:(uint64_t)noteID;
- (void)reveal:(BOOL)expanded;
- (void)collapseWithSuppress:(BOOL)suppress;
- (void)scheduleHide;
- (void)invalidateMotion;
- (void)activateItem:(NSInteger)item;
@end

static EdgePanel *panel;
static StickiesStrip *strip;

// Render the first GTK frame once at startup. The window stays transparent
// and ignores clicks until a real request to open a note.
static gboolean finishPreparation(gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (app.preparing && app.note == data) {
        gtk_widget_set_visible(app.note, FALSE);
        app.preparing = NO;
    }
    return G_SOURCE_REMOVE;
}

static void firstPaint(GdkFrameClock *clock, GtkWidget *note) {
    g_signal_handlers_disconnect_by_func(clock, firstPaint, note);
    // Unmap outside the frame clock, unless a click already ended preparation.
    g_idle_add_full(G_PRIORITY_DEFAULT, finishPreparation, g_object_ref(note), g_object_unref);
}

static void activateNoteAction(const char *name, GVariant *parameter) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (!app.note) return;
    [app rememberFrontmostApp];
    finishPreparation(app.note);
    g_action_group_activate_action(G_ACTION_GROUP(app.note), name, parameter);
}

static gboolean runCommand(gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (!app.note) return G_SOURCE_REMOVE;
    if (g_str_equal(data, "quit")) {
        GtkApplication *application = gtk_window_get_application(GTK_WINDOW(app.note));
        if (application) g_action_group_activate_action(G_ACTION_GROUP(application), "quit", NULL);
    } else {
        activateNoteAction(data, NULL);
    }
    return G_SOURCE_REMOVE;
}

@implementation StickiesStrip
- (instancetype)initWithFrame:(NSRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        _hovered = -1;
        _hoverPosition = NAN;
        _frontTab = -1;
        _hoverValues = [NSMutableArray array];
    }
    return self;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (NSArray *)tabs { return self.model[@"tabs"]; }
- (BOOL)editing {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    return !app.preparing && app.note && gtk_widget_get_mapped(app.note);
}
- (BOOL)motionEnabled {
    return [self.model[@"motion"] boolValue] &&
           !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
}
- (void)cancelTimers {
    [self.revealTimer invalidate];
    self.revealTimer = nil;
    [self.hideTimer invalidate];
    self.hideTimer = nil;
    self.deferredHide = NO;
}
- (void)stopDisplayLink {
    if (self.displayLink) {
        [self.displayLink invalidate];
        self.displayLink = nil;
    }
}
- (void)ensureDisplayLink {
    if (self.displayLink) return;
    self.lastTick = CACurrentMediaTime();
    CADisplayLink *link = [self displayLinkWithTarget:self selector:@selector(stepMotion:)];
    [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    self.displayLink = link;
}
- (void)invalidateMotion {
    [self cancelTimers];
    [self stopDisplayLink];
    self.stripAnimating = NO;
    self.suppressRevealUntilSettled = NO;
}
- (void)syncHoverCount {
    if (!self.hoverValues) self.hoverValues = [NSMutableArray array];
    NSUInteger count = self.tabs.count;
    while (self.hoverValues.count < count) [self.hoverValues addObject:@0.0];
    if (self.hoverValues.count > count)
        [self.hoverValues removeObjectsInRange:NSMakeRange(count, self.hoverValues.count - count)];
    if (self.frontTab >= (NSInteger)count) self.frontTab = -1;
}
- (CGFloat)hoverValueAt:(NSInteger)i {
    if (i < 0 || i >= (NSInteger)self.hoverValues.count) return 0.0;
    return self.hoverValues[i].doubleValue;
}
- (CGFloat)hoverTargetForIndex:(NSInteger)i {
    if (!self.expanded || !self.targetExpanded) return 0.0;
    if (![self.model[@"stacked"] boolValue]) return i == self.hovered ? 1.0 : 0.0;
    if (!isfinite(self.hoverPosition)) return 0.0;
    CGFloat distance = MIN(1.0, fabs(i - self.hoverPosition) / 1.5);
    return 0.5 * (1.0 + cos(M_PI * distance));
}
- (BOOL)pointerInHitRect {
    if (!self.window) return NO;
    NSPoint local = [self convertPoint:[self.window convertPointFromScreen:NSEvent.mouseLocation]
                              fromView:nil];
    return NSPointInRect(local, [self stripHitRect]);
}

- (CGFloat)currentEndPad {
    return self.expanded ? endPad : ([self.model[@"tag"] boolValue] ? tagEndPad : barEndPad);
}

- (CGFloat)tabLength {
    BOOL stacked = [self.model[@"stacked"] boolValue];
    CGFloat gap = stacked ? stackedGap : classicGap;
    CGFloat inset = stacked ? stackInset : classicInset;
    NSInteger rawVisible = [self.model[@"visible_notes"] integerValue];
    NSInteger visibleNotes = MAX(1, rawVisible > 0 ? rawVisible : 4);
    NSRect screen = screenWorkRect(stripScreen());
    CGFloat span = horizontalStrip() ? NSWidth(screen) : NSHeight(screen);
    CGFloat reserved = (visibleNotes - 1) * gap + 2 * inset + groupGap + 3 * depth + 36;
    if (!horizontalStrip()) {
        CGFloat maxLen = stacked ? stackedMaxLength : classicMaxLength;
        CGFloat avail = floor((span - reserved) / visibleNotes);
        return MAX(depth, MIN(maxLen, avail));
    }
    CGFloat avail = MAX(depth, floor((span - reserved) / visibleNotes));
    NSInteger count = (NSInteger)self.tabs.count;
    if (self.expanded && self.cachedHorizWidth > 0 &&
        self.cachedHorizCount == count && self.cachedHorizAvail == avail)
        return self.cachedHorizWidth;
    StripLook look = lookFromModel(self.model);
    NSDictionary *attrs = @{
        NSFontAttributeName: stripTabFont(),
        NSKernAttributeName: look == LookNotebook ? @0.3 : @0.4,
    };
    CGFloat maxTitleW = 0;
    for (NSDictionary *tab in self.tabs) {
        NSString *title = tab[@"title"];
        if (title) maxTitleW = MAX(maxTitleW, [title sizeWithAttributes:attrs].width);
    }
    CGFloat width = MIN(avail, MAX(64, MIN(90, ceil(maxTitleW) + 14)));
    self.cachedHorizWidth = width;
    self.cachedHorizCount = count;
    self.cachedHorizAvail = avail;
    return width;
}

- (CGFloat)toolsStart {
    NSUInteger count = self.tabs.count;
    if (!count) return 0;
    BOOL stacked = [self.model[@"stacked"] boolValue];
    CGFloat gap = stacked ? stackedGap : classicGap;
    CGFloat inset = stacked ? stackInset : classicInset;
    return 2 * inset + count * [self tabLength] + (count - 1) * gap + groupGap;
}

- (CGFloat)contentLengthForExpanded:(BOOL)expanded {
    if (expanded) return [self toolsStart] + 3 * depth;
    if ([self.model[@"tag"] boolValue]) return MAX(1, (NSInteger)self.tabs.count) * 10 + 23;
    return 44;
}

// Offset zero is left or top. The visible frame excludes the menu bar and Dock.
- (NSRect)targetFrameForExpanded:(BOOL)expanded {
    NSRect screen = screenWorkRect(stripScreen());
    BOOL tag = [self.model[@"tag"] boolValue];
    CGFloat contentLength = [self contentLengthForExpanded:expanded];
    CGFloat pad = expanded ? endPad : (tag ? tagEndPad : barEndPad);
    CGFloat thickness = expanded ? expandedThickness : (tag ? tagWindowThickness : barWindowThickness);
    CGFloat span = horizontalStrip() ? NSWidth(screen) : NSHeight(screen);
    CGFloat start = 18 + floor(MAX(0, span - contentLength - 36) * markerOffset);
    if (horizontalStrip()) {
        CGFloat y = dockEdge == NSMinYEdge ? NSMinY(screen) : NSMaxY(screen) - thickness;
        return NSMakeRect(NSMinX(screen) + start - pad, y, contentLength + 2 * pad, thickness);
    }
    CGFloat x = dockEdge == NSMinXEdge ? NSMinX(screen) : NSMaxX(screen) - thickness;
    return NSMakeRect(x, NSMaxY(screen) - start - contentLength - pad, thickness,
                      contentLength + 2 * pad);
}

- (NSRect)stripHitRect {
    CGFloat pad = [self currentEndPad];
    CGFloat length = [self contentLengthForExpanded:self.expanded];
    CGFloat thickness = self.expanded ? 28 : ([self.model[@"tag"] boolValue] ? 16 : 11);
    return [self rectAt:pad length:length thickness:thickness];
}

- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (self.trackingArea) [self removeTrackingArea:self.trackingArea];
    self.trackingArea = [[NSTrackingArea alloc]
        initWithRect:[self stripHitRect]
             options:NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved | NSTrackingActiveAlways
               owner:self
            userInfo:nil];
    [self addTrackingArea:self.trackingArea];
}

- (NSView *)hitTest:(NSPoint)point {
    NSPoint local = [self convertPoint:point fromView:self.superview];
    return NSPointInRect(local, [self stripHitRect]) ? [super hitTest:point] : nil;
}

- (void)positionUndo {
    if (!self.toast) return;
    NSRect frame = self.window.frame;
    NSRect work = screenWorkRect(stripScreen());
    NSSize size = self.toast.frame.size;
    CGFloat x = NSMidX(frame) - size.width / 2;
    CGFloat y = NSMidY(frame) - size.height / 2;
    // Place the visible toast card 8 pt inward from the 22 pt strip edge.
    CGFloat inset = depth + 8 - toastPad;
    switch (dockEdge) {
        case NSMinXEdge: x = NSMinX(work) + inset; break;
        case NSMaxXEdge: x = NSMaxX(work) - inset - size.width; break;
        case NSMinYEdge: y = NSMinY(work) + inset; break;
        case NSMaxYEdge: y = NSMaxY(work) - inset - size.height; break;
    }
    x = MAX(NSMinX(work) - toastPad, MIN(x, NSMaxX(work) - size.width + toastPad));
    y = MAX(NSMinY(work) - toastPad, MIN(y, NSMaxY(work) - size.height + toastPad));
    [self.toast setFrameOrigin:NSMakePoint(floor(x), floor(y))];
}

- (void)hideUndo {
    [self.expiry invalidate];
    self.expiry = nil;
    if (self.fadingToast) {
        [self.fadingToast orderOut:nil];
        self.fadingToast = nil;
    }
    [self.toast orderOut:nil];
    self.toast = nil;
}

- (void)expireUndo {
    self.expiry = nil;
    EdgePanel *closing = self.toast;
    if (!closing) return;
    self.toast = nil;
    BOOL fade = [self.model[@"motion"] boolValue] &&
                !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    if (!fade) {
        [closing orderOut:nil];
        return;
    }
    if (self.fadingToast) [self.fadingToast orderOut:nil];
    self.fadingToast = closing;
    __weak StickiesStrip *weakSelf = self;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = 0.12;
        [[closing animator] setAlphaValue:0];
    } completionHandler:^{
        [closing orderOut:nil];
        StickiesStrip *strongSelf = weakSelf;
        if (strongSelf && strongSelf.fadingToast == closing) strongSelf.fadingToast = nil;
    }];
}

- (void)restoreNote:(uint64_t)noteID {
    [self hideUndo];
    activateNoteAction("undo-delete", g_variant_new_uint64(noteID));
}

- (void)showUndo:(uint64_t)noteID {
    [self hideUndo];
    self.deletedID = noteID;
    NSSize size = toastSizeForView(@"Note deleted", @"Undo");
    EdgePanel *toast = [[EdgePanel alloc] initWithContentRect:NSMakeRect(0, 0, size.width, size.height)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    toast.level = NSFloatingWindowLevel;
    BOOL hideFullscreen = self.model[@"hide_fullscreen"] ? [self.model[@"hide_fullscreen"] boolValue] : YES;
    toast.collectionBehavior = stripCollectionBehavior(hideFullscreen);
    toast.hidesOnDeactivate = NO;
    toast.opaque = NO;
    toast.backgroundColor = NSColor.clearColor;
    toast.hasShadow = NO;
    toast.acceptsMouseMovedEvents = YES;
    UndoToastView *view = [[UndoToastView alloc] initWithFrame:toast.contentView.bounds
                                                          look:lookFromModel(self.model)
                                                        noteID:noteID];
    __weak StickiesStrip *weakSelf = self;
    view.onUndo = ^(uint64_t deletedID) {
        [weakSelf restoreNote:deletedID];
    };
    toast.contentView = view;
    self.toast = toast;
    [self positionUndo];
    BOOL fade = [self.model[@"motion"] boolValue] &&
                !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    toast.alphaValue = fade ? 0 : 1;
    [toast orderFrontRegardless];
    if (fade) {
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.12;
            [[toast animator] setAlphaValue:1];
        } completionHandler:nil];
    }
    self.expiry = [NSTimer scheduledTimerWithTimeInterval:6 repeats:NO block:^(NSTimer *timer) {
        [weakSelf expireUndo];
    }];
}

- (void)finishCollapseSettled {
    self.stripAnimating = NO;
    self.stripProgress = 0.0;
    self.expanded = NO;
    self.targetExpanded = NO;
    self.cachedHorizWidth = 0;
    self.hovered = -1;
    self.hoverPosition = NAN;
    self.frontTab = -1;
    for (NSUInteger i = 0; i < self.hoverValues.count; i++) self.hoverValues[i] = @0.0;
    self.suppressRevealUntilSettled = NO;
    [self stopDisplayLink];
    NSRect frame = [self targetFrameForExpanded:NO];
    if (!NSEqualRects(frame, self.window.frame)) [self.window setFrame:frame display:YES];
    [self updateTrackingAreas];
    [self positionUndo];
    self.needsDisplay = YES;
}

- (void)finishStripMotion {
    self.stripAnimating = NO;
    if (self.targetExpanded) {
        self.stripProgress = 1.0;
        if (self.deferredHide) {
            self.deferredHide = NO;
            if (!self.editing && ![self pointerInHitRect]) [self armHideTimer];
        }
    } else {
        [self finishCollapseSettled];
    }
}

- (void)stepMotion:(CADisplayLink *)link {
    CFTimeInterval now = CACurrentMediaTime();
    CFTimeInterval dt = MIN(0.05, MAX(0.0, now - self.lastTick));
    self.lastTick = now;
    if (self.stripAnimating) {
        CGFloat t = self.animDuration > 0 ? MIN(1.0, (now - self.animStart) / self.animDuration)
                                          : 1.0;
        CGFloat eased = 1.0 - pow(1.0 - t, 3.0);
        self.stripProgress = self.animFrom + (self.animTo - self.animFrom) * eased;
        if (t >= 1.0) [self finishStripMotion];
    }
    if (self.expanded && self.tabs.count > 0) {
        [self syncHoverCount];
        BOOL hoverActive = NO;
        BOOL anyNonZero = NO;
        BOOL motion = [self motionEnabled];
        CGFloat remaining = exp(-dt * log(10.0) * 2.0 / 0.12);
        for (NSInteger i = 0; i < (NSInteger)self.tabs.count; i++) {
            CGFloat target = [self hoverTargetForIndex:i];
            CGFloat cur = self.hoverValues[i].doubleValue;
            CGFloat next = motion ? (target + (cur - target) * remaining) : target;
            if (fabs(next - target) < 0.001) {
                next = target;
            } else {
                hoverActive = YES;
            }
            if (next > 0.0) anyNonZero = YES;
            self.hoverValues[i] = @(next);
        }
        if (!isfinite(self.hoverPosition) && !anyNonZero) self.frontTab = -1;
        if (!self.stripAnimating && !hoverActive) [self stopDisplayLink];
    } else if (!self.stripAnimating) {
        [self stopDisplayLink];
    }
    self.needsDisplay = YES;
}

- (void)scheduleReveal {
    if (self.suppressRevealUntilSettled || ![self.model[@"hover"] boolValue]) return;
    [self cancelTimers];
    if (self.stripAnimating && !self.targetExpanded) {
        [self reveal:YES];
        return;
    }
    if (self.expanded && self.targetExpanded) return;
    __weak StickiesStrip *weakSelf = self;
    self.revealTimer = [NSTimer scheduledTimerWithTimeInterval:0.14 repeats:NO
                                                         block:^(NSTimer *timer) {
        StickiesStrip *strongSelf = weakSelf;
        if (!strongSelf) return;
        strongSelf.revealTimer = nil;
        if (!strongSelf.suppressRevealUntilSettled &&
            [strongSelf.model[@"hover"] boolValue] &&
            !strongSelf.expanded &&
            [strongSelf pointerInHitRect])
            [strongSelf reveal:YES];
    }];
}

- (void)armHideTimer {
    [self.hideTimer invalidate];
    __weak StickiesStrip *weakSelf = self;
    self.hideTimer = [NSTimer scheduledTimerWithTimeInterval:0.35 repeats:NO
                                                       block:^(NSTimer *timer) {
        StickiesStrip *strongSelf = weakSelf;
        if (!strongSelf) return;
        strongSelf.hideTimer = nil;
        if (strongSelf.expanded && !strongSelf.editing && ![strongSelf pointerInHitRect])
            [strongSelf collapseWithSuppress:NO];
    }];
}

- (void)scheduleHide {
    if (!self.expanded || self.editing) return;
    [self.revealTimer invalidate];
    self.revealTimer = nil;
    if (self.stripAnimating && self.targetExpanded) {
        self.deferredHide = YES;
        return;
    }
    [self armHideTimer];
}

- (void)setExpandedState:(BOOL)expanded suppress:(BOOL)suppress {
    [self syncHoverCount];
    if (expanded) {
        [self cancelTimers];
        self.suppressRevealUntilSettled = NO;
    }
    BOOL wasExpanded = self.expanded;
    self.targetExpanded = expanded;
    if (expanded) {
        self.expanded = YES;
        NSRect frame = [self targetFrameForExpanded:YES];
        if (!NSEqualRects(frame, self.window.frame)) [self.window setFrame:frame display:YES];
        [self updateTrackingAreas];
        [self positionUndo];
        if ([self motionEnabled] &&
            (!wasExpanded || self.stripAnimating || self.stripProgress < 1.0)) {
            self.animFrom = self.stripProgress;
            self.animTo = 1.0;
            self.animStart = CACurrentMediaTime();
            self.animDuration = 0.16;
            self.stripAnimating = YES;
            [self ensureDisplayLink];
        } else {
            self.stripAnimating = NO;
            self.stripProgress = 1.0;
            [self stopDisplayLink];
        }
    } else {
        self.hovered = -1;
        self.hoverPosition = NAN;
        if ([self motionEnabled] &&
            (wasExpanded || self.stripAnimating || self.stripProgress > 0.0)) {
            self.expanded = YES;
            self.animFrom = self.stripProgress;
            self.animTo = 0.0;
            self.animStart = CACurrentMediaTime();
            self.animDuration = 0.11;
            self.stripAnimating = YES;
            [self ensureDisplayLink];
        } else {
            [self finishCollapseSettled];
            return;
        }
    }
    self.needsDisplay = YES;
}

- (void)reveal:(BOOL)expanded {
    if (expanded)
        [self setExpandedState:YES suppress:NO];
    else
        [self collapseWithSuppress:NO];
}

- (void)collapseWithSuppress:(BOOL)suppress {
    [self cancelTimers];
    // Already collapsed and settled: never leave hover reveal stuck off.
    if (!self.expanded && !self.stripAnimating && self.stripProgress <= 0.0) {
        self.suppressRevealUntilSettled = NO;
        return;
    }
    self.suppressRevealUntilSettled = suppress;
    [self setExpandedState:NO suppress:suppress];
}

// The strip view is flipped. Its local y grows down, unlike screen coordinates.
- (NSRect)rectAt:(CGFloat)along length:(CGFloat)length thickness:(CGFloat)size {
    if (horizontalStrip()) {
        CGFloat y = dockEdge == NSMinYEdge ? NSHeight(self.bounds) - size : 0;
        return NSMakeRect(along, y, length, size);
    }
    CGFloat x = dockEdge == NSMinXEdge ? 0 : NSWidth(self.bounds) - size;
    return NSMakeRect(x, along, size, length);
}

- (BOOL)selectedTab:(NSInteger)i {
    return self.editing && [self.tabs[i][@"id"] isEqual:self.model[@"current"]];
}

// Resting centers drive the zoom, so growing a tab cannot move its own target.
- (CGFloat)growth:(NSInteger)i {
    return 0.24 * [self hoverValueAt:i];
}

- (NSRect)ticketAt:(NSInteger)i {
    CGFloat len = [self tabLength];
    if (![self.model[@"stacked"] boolValue]) {
        CGFloat pull = [self selectedTab:i] ? 4.0 : 4.0 * [self hoverValueAt:i];
        CGFloat pitch = len + classicGap;
        return [self rectAt:endPad + classicInset + i * pitch length:len thickness:depth + pull];
    }
    CGFloat pitch = len + stackedGap;
    CGFloat position = endPad + stackInset + i * pitch;
    // Split extra length between the two ends, preserving six points of overlap.
    for (NSInteger j = 0; j < (NSInteger)self.tabs.count; j++)
        position += (j < i ? 0.5 : -0.5) * len * [self growth:j];
    CGFloat scale = 1 + [self growth:i];
    return [self rectAt:position length:len * scale thickness:depth * scale];
}

// Paint from the outside in. Use the same order when picking overlapping tabs.
- (NSArray<NSNumber *> *)paintOrder {
    NSMutableArray *order = [NSMutableArray array];
    NSInteger first = 0, last = (NSInteger)self.tabs.count - 1;
    while (first <= last) {
        if (self.frontTab >= 0 && labs(self.frontTab - first) < labs(last - self.frontTab))
            [order addObject:@(last--)];
        else
            [order addObject:@(first++)];
    }
    return order;
}

- (NSInteger)itemAt:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat along = (horizontalStrip() ? point.x : point.y) - endPad;
    CGFloat tools = [self toolsStart];
    if (along >= tools && along < tools + 3 * depth &&
        NSPointInRect(point, [self rectAt:endPad + tools length:3 * depth thickness:28]))
        return self.tabs.count + (NSInteger)((along - tools) / depth);
    if (!self.tabs.count) return -1;
    // Keep the original full-depth click targets for Classic tabs.
    if (![self.model[@"stacked"] boolValue]) {
        CGFloat len = [self tabLength];
        CGFloat pitch = len + classicGap;
        CGFloat span = tools - groupGap;
        if (along < classicInset || along >= span ||
            !NSPointInRect(point, [self rectAt:endPad + classicInset length:span - classicInset
                                     thickness:28]))
            return -1;
        NSInteger index = (NSInteger)((along - classicInset) / pitch);
        return (index < (NSInteger)self.tabs.count &&
                along - classicInset - index * pitch < len)
                   ? index
                   : -1;
    }
    for (NSNumber *item in [self.paintOrder reverseObjectEnumerator]) {
        NSInteger i = item.integerValue;
        if (NSPointInRect(point, [self ticketAt:i])) return i;
    }
    return -1;
}

- (void)mouseEntered:(NSEvent *)event {
    if (!self.editing) [(StickiesApplication *)NSApp rememberFrontmostApp];
    [self.hideTimer invalidate];
    self.hideTimer = nil;
    self.deferredHide = NO;
    if (!self.expanded || !self.targetExpanded) [self scheduleReveal];
}
- (void)mouseMoved:(NSEvent *)event {
    if (!self.expanded || !self.targetExpanded) return;
    [self syncHoverCount];
    BOOL stacked = [self.model[@"stacked"] boolValue];
    if (stacked) {
        NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
        CGFloat along = (horizontalStrip() ? point.x : point.y) - endPad;
        NSInteger count = self.tabs.count;
        CGFloat len = [self tabLength];
        CGFloat pitch = len + stackedGap;
        CGFloat pos = (along - stackInset - len / 2.0) / pitch;
        CGFloat tabEnd = [self toolsStart] - groupGap;
        self.hoverPosition = (count && along >= 0 && along < tabEnd)
                                 ? MAX(0, MIN(count - 1, pos))
                                 : NAN;
        if (isfinite(self.hoverPosition))
            self.frontTab = (NSInteger)llround(self.hoverPosition);
    }
    NSInteger item = [self itemAt:event];
    if (!stacked && item >= 0 && item < (NSInteger)self.tabs.count) self.frontTab = item;
    BOOL changed = stacked || self.hovered != item;
    self.hovered = item;
    if ([self motionEnabled]) {
        if (changed && self.tabs.count > 0) [self ensureDisplayLink];
    } else {
        for (NSInteger i = 0; i < (NSInteger)self.tabs.count; i++)
            self.hoverValues[i] = @([self hoverTargetForIndex:i]);
        if (!isfinite(self.hoverPosition) &&
            !(self.hovered >= 0 && self.hovered < (NSInteger)self.tabs.count))
            self.frontTab = -1;
    }
    if (changed) self.needsDisplay = YES;
}
- (void)mouseExited:(NSEvent *)event {
    if ([self pointerInHitRect]) return;
    [self.revealTimer invalidate];
    self.revealTimer = nil;
    self.hovered = -1;
    self.hoverPosition = NAN;
    if (self.expanded) {
        if ([self motionEnabled]) {
            if (self.tabs.count > 0) [self ensureDisplayLink];
        } else {
            for (NSUInteger i = 0; i < self.hoverValues.count; i++) self.hoverValues[i] = @0.0;
            self.frontTab = -1;
        }
        if (!self.editing) [self scheduleHide];
    }
    self.needsDisplay = YES;
}

- (void)mouseDown:(NSEvent *)event {
    if (!self.expanded || !self.targetExpanded) {
        [self cancelTimers];
        [self reveal:YES];
        return;
    }
    [self activateItem:[self itemAt:event]];
}

- (void)activateItem:(NSInteger)item {
    if (item < 0) return;
    // Dispatch on mouse-down so the editor can accept the very next key.
    NSInteger tool = item - (NSInteger)self.tabs.count;
    if (tool < 0) {
        NSNumber *noteID = self.tabs[item][@"id"];
        activateNoteAction("open", g_variant_new_uint64(noteID.unsignedLongLongValue));
    } else if (tool < 3) {
        const char *actions[] = {"new", "search", "all"};
        activateNoteAction(actions[tool], NULL);
    }
}

- (void)drawCleanSheenInContext:(CGContextRef)ctx rect:(NSRect)rect {
    CGColorSpaceRef space = CGColorSpaceCreateDeviceRGB();
    if (!space) return;
    CGFloat components[] = {
        1.0, 1.0, 1.0, 0.14,
        1.0, 1.0, 1.0, 0.00,
        0.0, 0.0, 0.0, 0.04,
    };
    CGFloat locations[] = {0.0, 0.6, 1.0};
    CGGradientRef gradient = CGGradientCreateWithColorComponents(space, components, locations, 3);
    CGColorSpaceRelease(space);
    if (!gradient) return;
    // CSS 160deg in flipped (y-down) coordinates points along (sin 160, -cos 160).
    CGFloat dx = sin(160.0 * M_PI / 180.0);
    CGFloat dy = -cos(160.0 * M_PI / 180.0);
    CGFloat span = (fabs(dx) * NSWidth(rect) + fabs(dy) * NSHeight(rect)) / 2.0;
    CGPoint center = NSMakePoint(NSMidX(rect), NSMidY(rect));
    CGContextDrawLinearGradient(
        ctx, gradient,
        CGPointMake(center.x - dx * span, center.y - dy * span),
        CGPointMake(center.x + dx * span, center.y + dy * span),
        kCGGradientDrawsBeforeStartLocation | kCGGradientDrawsAfterEndLocation);
    CGGradientRelease(gradient);
}

- (void)drawCleanHighlightInContext:(CGContextRef)ctx rect:(NSRect)rect
                             radius:(CGFloat)radius topColor:(NSColor *)topColor
                        bottomColor:(NSColor *)bottomColor {
    CGFloat minX = NSMinX(rect), maxX = NSMaxX(rect);
    CGFloat minY = NSMinY(rect), maxY = NSMaxY(rect);
    CGContextSetLineWidth(ctx, 1.0);
    // Inward and top/start highlight, aligned inside the clipped path.
    if (topColor) {
        CGContextSetStrokeColorWithColor(ctx, topColor.CGColor);
        CGPathRef border = createTabPath(rect, radius, NO, 0.5);
        CGContextAddPath(ctx, border);
        CGContextStrokePath(ctx);
        CGPathRelease(border);
    }
    if (bottomColor) {
        CGContextSetStrokeColorWithColor(ctx, bottomColor.CGColor);
        CGContextBeginPath(ctx);
        if (horizontalStrip()) {
            CGContextMoveToPoint(ctx, maxX - 0.5, minY);
            CGContextAddLineToPoint(ctx, maxX - 0.5, maxY);
        } else {
            CGContextMoveToPoint(ctx, minX, maxY - 0.5);
            CGContextAddLineToPoint(ctx, maxX, maxY - 0.5);
        }
        CGContextStrokePath(ctx);
    }
}

- (void)drawAccentStripeInContext:(CGContextRef)ctx rect:(NSRect)rect
                            color:(NSColor *)accent leading:(BOOL)leading {
    NSRect stripe;
    if (leading) {
        stripe = horizontalStrip()
                     ? NSMakeRect(NSMinX(rect), NSMinY(rect), 2, NSHeight(rect))
                     : NSMakeRect(NSMinX(rect), NSMinY(rect), NSWidth(rect), 2);
    } else {
        switch (dockEdge) {
            case NSMaxXEdge:
                stripe = NSMakeRect(NSMinX(rect), NSMinY(rect), 2, NSHeight(rect));
                break;
            case NSMinXEdge:
                stripe = NSMakeRect(NSMaxX(rect) - 2, NSMinY(rect), 2, NSHeight(rect));
                break;
            case NSMaxYEdge:
                stripe = NSMakeRect(NSMinX(rect), NSMaxY(rect) - 2, NSWidth(rect), 2);
                break;
            case NSMinYEdge:
                stripe = NSMakeRect(NSMinX(rect), NSMinY(rect), NSWidth(rect), 2);
                break;
        }
    }
    CGContextSetFillColorWithColor(ctx, accent.CGColor);
    CGContextFillRect(ctx, stripe);
}

- (void)drawTabAt:(NSInteger)index rect:(NSRect)ticket look:(StripLook)look {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    NSDictionary *tab = self.tabs[index];
    BOOL active = [self selectedTab:index];
    BOOL stacked = [self.model[@"stacked"] boolValue];
    NSColor *tabFill = colorFromArray(tab[@"fill"], NSColor.whiteColor);
    NSColor *accent = colorFromArray(tab[@"accent"], tabFill);
    CGFloat radius = look == LookPlayfulWavy ? 12 : (look == LookNotebook ? 8 : 10);
    CGFloat sdx = 0, sdy = 0;
    edgeShadowOffset(look == LookPaper && active, &sdx, &sdy);

    NSColor *fill, *ink, *border = nil, *shadowColor;
    CGFloat borderWidth = 1.0, shadowBlur = 6;
    BOOL leadingStripe = NO, inwardStripe = NO;
    switch (look) {
        case LookPlayfulClean:
            fill = tabFill;
            ink = srgb(0.125, 0.161, 0.137, 1);
            shadowColor = srgb(0, 0, 0, 0.24);
            break;
        case LookPlayfulWavy:
            fill = tabFill;
            ink = srgb(0.125, 0.161, 0.137, 1);
            border = ink;
            borderWidth = 1.5;
            shadowBlur = 0;
            shadowColor = srgb(0.078, 0.094, 0.082, 0.64);
            break;
        case LookPaper:
            fill = active ? srgb(1.0, 0.976, 0.922, 1) : srgb(0.980, 0.957, 0.894, 1);
            ink = srgb(0.188, 0.161, 0.133, 1);
            border = srgb(0.188, 0.161, 0.133, stacked && active ? 0.56 : 0.16);
            shadowBlur = active ? 8 : 6;
            shadowColor = srgb(0.094, 0.071, 0.039, active ? 0.30 : 0.22);
            leadingStripe = YES;
            break;
        case LookMinimalLight:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.145, 0.173, 0.204, 1);
            border = stacked && active ? srgb(0.145, 0.173, 0.204, 0.56)
                                       : srgb(0.851, 0.878, 0.910, 1);
            shadowColor = srgb(0.063, 0.094, 0.157, 0.10);
            inwardStripe = YES;
            break;
        case LookMinimalDark:
            fill = active ? srgb(0.184, 0.208, 0.259, 1) : srgb(0.149, 0.165, 0.200, 1);
            ink = srgb(0.929, 0.941, 0.957, 1);
            border = stacked && active ? srgb(0.929, 0.941, 0.957, 0.56)
                                       : srgb(0.239, 0.263, 0.314, 1);
            shadowBlur = 8;
            shadowColor = srgb(0, 0, 0, 0.42);
            inwardStripe = YES;
            break;
        case LookNotebook:
            fill = active ? srgb(0.906, 0.929, 0.957, 1) : srgb(0.984, 0.973, 0.945, 1);
            ink = active ? srgb(0.173, 0.310, 0.620, 1) : srgb(0.165, 0.141, 0.125, 1);
            border = stacked && active ? srgb(0.392, 0.502, 0.706, 1)
                     : active          ? srgb(0.659, 0.722, 0.816, 1)
                                       : srgb(0.773, 0.749, 0.706, 1);
            shadowColor = srgb(0.165, 0.125, 0.078, 0.18);
            inwardStripe = YES;
            break;
    }

    CGPathRef path = createTabPath(ticket, radius, YES, 0);
    CGContextSaveGState(ctx);
    applyCSSShadow(ctx, sdx, sdy, shadowBlur, shadowColor);
    CGContextAddPath(ctx, path);
    CGContextSetFillColorWithColor(ctx, fill.CGColor);
    CGContextFillPath(ctx);
    CGContextRestoreGState(ctx);

    CGContextSaveGState(ctx);
    CGContextAddPath(ctx, path);
    CGContextClip(ctx);
    if (look == LookPlayfulClean) {
        [self drawCleanSheenInContext:ctx rect:ticket];
        [self drawCleanHighlightInContext:ctx rect:ticket radius:radius
                                 topColor:srgb(1, 1, 1, 0.26)
                              bottomColor:srgb(0, 0, 0, 0.06)];
    }
    if (leadingStripe || inwardStripe)
        [self drawAccentStripeInContext:ctx rect:ticket color:accent leading:leadingStripe];
    CGContextRestoreGState(ctx);
    CGPathRelease(path);

    if (border) {
        CGPathRef borderPath = createTabPath(ticket, radius, NO, borderWidth / 2.0);
        CGContextSaveGState(ctx);
        CGContextSetStrokeColorWithColor(ctx, border.CGColor);
        CGContextSetLineWidth(ctx, borderWidth);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextAddPath(ctx, borderPath);
        CGContextStrokePath(ctx);
        CGContextRestoreGState(ctx);
        CGPathRelease(borderPath);
    }

    if (stacked && active && (look == LookPlayfulClean || look == LookPlayfulWavy)) {
        CGFloat inset = look == LookPlayfulWavy ? 3.5 : 1.5;
        NSColor *outline = srgb(0.125, 0.161, 0.137, look == LookPlayfulWavy ? 0.38 : 0.52);
        CGPathRef outlinePath = createTabPath(ticket, radius, NO, inset);
        CGContextSaveGState(ctx);
        CGContextSetStrokeColorWithColor(ctx, outline.CGColor);
        CGContextSetLineWidth(ctx, 1.0);
        CGContextAddPath(ctx, outlinePath);
        CGContextStrokePath(ctx);
        CGContextRestoreGState(ctx);
        CGPathRelease(outlinePath);
    }

    CGFloat length = [self tabLength];
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.alignment = NSTextAlignmentCenter;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    [NSGraphicsContext saveGraphicsState];
    NSAffineTransform *turn = [NSAffineTransform transform];
    [turn translateXBy:NSMidX(ticket) yBy:NSMidY(ticket)];
    if (!horizontalStrip()) [turn rotateByDegrees:dockEdge == NSMinXEdge ? -90 : 90];
    if (stacked) [turn scaleBy:1 + [self growth:index]];
    [turn concat];
    [tab[@"title"] drawInRect:NSMakeRect(6 - length / 2, -6.5, length - 12, 13)
               withAttributes:@{
                   NSFontAttributeName: stripTabFont(),
                   NSForegroundColorAttributeName: ink,
                   NSKernAttributeName: look == LookNotebook ? @0.3 : @0.4,
                   NSParagraphStyleAttributeName: style,
               }];
    [NSGraphicsContext restoreGraphicsState];
}

- (void)drawUtilitiesWithLook:(StripLook)look {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    CGFloat along = endPad + [self toolsStart];
    NSRect tools = [self rectAt:along length:3 * depth thickness:depth];
    CGFloat radius = look == LookPlayfulWavy ? 12 : (look == LookNotebook ? 8 : 10);
    CGFloat sdx = 0, sdy = 0;
    edgeShadowOffset(NO, &sdx, &sdy);

    NSColor *fill, *ink, *border = nil, *divider, *shadowColor;
    CGFloat borderWidth = 1.0, shadowBlur = 6;
    switch (look) {
        case LookPlayfulClean:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.125, 0.161, 0.137, 1);
            divider = srgb(0.125, 0.161, 0.137, 0.08);
            shadowColor = srgb(0, 0, 0, 0.22);
            break;
        case LookPlayfulWavy:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.125, 0.161, 0.137, 1);
            border = ink;
            borderWidth = 1.5;
            divider = srgb(0.125, 0.161, 0.137, 0.08);
            shadowBlur = 0;
            shadowColor = srgb(0.078, 0.094, 0.082, 0.64);
            break;
        case LookPaper:
            fill = srgb(0.980, 0.957, 0.894, 1);
            ink = srgb(0.188, 0.161, 0.133, 1);
            border = srgb(0.188, 0.161, 0.133, 0.16);
            divider = srgb(0.188, 0.161, 0.133, 0.10);
            shadowColor = srgb(0.094, 0.071, 0.039, 0.20);
            break;
        case LookMinimalLight:
            fill = srgb(1, 1, 1, 1);
            ink = srgb(0.145, 0.173, 0.204, 1);
            border = srgb(0.851, 0.878, 0.910, 1);
            divider = srgb(0.145, 0.173, 0.204, 0.08);
            shadowColor = srgb(0.063, 0.094, 0.157, 0.09);
            break;
        case LookMinimalDark:
            fill = srgb(0.149, 0.165, 0.200, 1);
            ink = srgb(0.929, 0.941, 0.957, 1);
            border = srgb(0.239, 0.263, 0.314, 1);
            divider = srgb(0.929, 0.941, 0.957, 0.09);
            shadowBlur = 8;
            shadowColor = srgb(0, 0, 0, 0.40);
            break;
        case LookNotebook:
            fill = srgb(0.984, 0.973, 0.945, 1);
            ink = srgb(0.165, 0.141, 0.125, 1);
            border = srgb(0.773, 0.749, 0.706, 1);
            divider = srgb(0.165, 0.141, 0.125, 0.10);
            shadowColor = srgb(0.165, 0.125, 0.078, 0.16);
            break;
    }

    CGPathRef path = createTabPath(tools, radius, YES, 0);
    CGContextSaveGState(ctx);
    applyCSSShadow(ctx, sdx, sdy, shadowBlur, shadowColor);
    CGContextAddPath(ctx, path);
    CGContextSetFillColorWithColor(ctx, fill.CGColor);
    CGContextFillPath(ctx);
    CGContextRestoreGState(ctx);

    CGContextSaveGState(ctx);
    CGContextAddPath(ctx, path);
    CGContextClip(ctx);
    if (look == LookPlayfulClean)
        [self drawCleanHighlightInContext:ctx rect:tools radius:radius
                                 topColor:srgb(1, 1, 1, 0.70) bottomColor:nil];

    NSArray<NSString *> *fallbacks = @[@"plus", @"magnifyingglass", @"square.grid.2x2"];
    NSInteger baseSlot = look == LookNotebook ? 3 : 0;
    NSInteger index = (NSInteger)self.tabs.count;
    for (NSInteger t = 0; t < 3; t++) {
        NSRect button = [self rectAt:along + t * depth length:depth thickness:depth];
        BOOL hovered = self.hovered == index + t;
        NSColor *tint = (hovered && look == LookNotebook) ? srgb(0.173, 0.310, 0.620, 1) : ink;
        if (hovered) {
            CGContextSetFillColorWithColor(ctx, [tint colorWithAlphaComponent:0.07].CGColor);
            CGContextFillRect(ctx, button);
        }
        if (t > 0) {
            CGContextSetStrokeColorWithColor(ctx, divider.CGColor);
            CGContextSetLineWidth(ctx, 1.0);
            CGContextBeginPath(ctx);
            if (horizontalStrip()) {
                CGFloat x = NSMinX(button) + 0.5;
                CGContextMoveToPoint(ctx, x, NSMinY(button));
                CGContextAddLineToPoint(ctx, x, NSMaxY(button));
            } else {
                CGFloat y = NSMinY(button) + 0.5;
                CGContextMoveToPoint(ctx, NSMinX(button), y);
                CGContextAddLineToPoint(ctx, NSMaxX(button), y);
            }
            CGContextStrokePath(ctx);
        }
        NSRect iconRect = NSInsetRect(button, 4.5, 4.5);
        CGImageRef mask = edgeIconMasks[baseSlot + t];
        if (mask) {
            drawIconMask(ctx, mask, iconRect, tint);
        } else {
            NSImage *icon = [NSImage imageWithSystemSymbolName:fallbacks[t]
                                      accessibilityDescription:nil];
            NSImageSymbolConfiguration *cfg =
                [NSImageSymbolConfiguration configurationWithHierarchicalColor:tint];
            icon = [icon imageWithSymbolConfiguration:cfg];
            [icon drawInRect:iconRect fromRect:NSZeroRect
                   operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES
                       hints:nil];
        }
    }
    CGContextRestoreGState(ctx);
    CGPathRelease(path);

    if (border) {
        CGPathRef borderPath = createTabPath(tools, radius, NO, borderWidth / 2.0);
        CGContextSaveGState(ctx);
        CGContextSetStrokeColorWithColor(ctx, border.CGColor);
        CGContextSetLineWidth(ctx, borderWidth);
        CGContextSetLineJoin(ctx, kCGLineJoinRound);
        CGContextAddPath(ctx, borderPath);
        CGContextStrokePath(ctx);
        CGContextRestoreGState(ctx);
        CGPathRelease(borderPath);
    }
}

// Map a single flared tag shape to the four screen edges.
- (NSPoint)tagPoint:(CGFloat)along inset:(CGFloat)inset {
    if (horizontalStrip())
        return NSMakePoint(along, dockEdge == NSMinYEdge ? NSHeight(self.bounds) - inset : inset);
    return NSMakePoint(dockEdge == NSMinXEdge ? inset : NSWidth(self.bounds) - inset, along);
}

- (CGFloat)markerAlongInExpanded {
    NSRect screen = screenWorkRect(stripScreen());
    CGFloat span = horizontalStrip() ? NSWidth(screen) : NSHeight(screen);
    CGFloat collapsedLen = [self contentLengthForExpanded:NO];
    CGFloat expandedLen = [self contentLengthForExpanded:YES];
    CGFloat collapsedStart = 18 + floor(MAX(0, span - collapsedLen - 36) * markerOffset);
    CGFloat expandedStart = 18 + floor(MAX(0, span - expandedLen - 36) * markerOffset);
    return collapsedStart - (expandedStart - endPad);
}

- (NSBezierPath *)tagPathWithLength:(CGFloat)len atAlong:(CGFloat)baseAlong
                       inwardOffset:(CGFloat)inward alongOffset:(CGFloat)shift close:(BOOL)close {
    CGFloat tagDepth = 15.0;
    CGFloat f = MIN(14.0, len * 0.44);
    CGFloat a = baseAlong + shift;
    NSBezierPath *tag = [NSBezierPath bezierPath];
    [tag moveToPoint:[self tagPoint:a inset:inward]];
    [tag curveToPoint:[self tagPoint:a + f inset:tagDepth + inward]
        controlPoint1:[self tagPoint:a + f * 0.56 inset:inward]
        controlPoint2:[self tagPoint:a + f * 0.28 inset:tagDepth + inward]];
    [tag lineToPoint:[self tagPoint:a + len - f inset:tagDepth + inward]];
    [tag curveToPoint:[self tagPoint:a + len inset:inward]
        controlPoint1:[self tagPoint:a + len - f * 0.28 inset:tagDepth + inward]
        controlPoint2:[self tagPoint:a + len - f * 0.56 inset:inward]];
    if (close) [tag closePath];
    return tag;
}

- (void)drawBarWithLook:(StripLook)look atAlong:(CGFloat)baseAlong {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    NSRect rect = [self rectAt:baseAlong + 4 length:36 thickness:9];
    rect = horizontalStrip() ? NSInsetRect(rect, 0, 3) : NSInsetRect(rect, 3, 0);
    NSBezierPath *bar = [NSBezierPath bezierPathWithRoundedRect:rect xRadius:1.5 yRadius:1.5];
    BOOL dark = look == LookMinimalDark;
    NSColor *fill = dark ? srgb(0.910, 0.925, 0.949, 0.82) : srgb(1, 1, 1, 0.86);
    NSColor *border = dark ? srgb(0.043, 0.051, 0.071, 0.52) : srgb(0.078, 0.094, 0.122, 0.30);
    NSColor *shadowColor = srgb(0, 0, 0, dark ? 0.35 : 0.22);
    CGContextSaveGState(ctx);
    applyCSSShadow(ctx, 0, 1, dark ? 5 : 4, shadowColor);
    [fill setFill];
    [bar fill];
    CGContextRestoreGState(ctx);
    bar.lineWidth = 1.0;
    [border setStroke];
    [bar stroke];
}

- (void)drawTagWithLook:(StripLook)look atAlong:(CGFloat)baseAlong {
    NSInteger count = MAX(1, (NSInteger)self.tabs.count);
    CGFloat len = count * 10 + 23;
    NSColor *fill, *border, *shadowRGB;
    CGFloat borderWidth = 1.0;
    switch (look) {
        case LookPlayfulWavy:
            fill = srgb(1, 1, 1, 1);
            border = srgb(0.125, 0.161, 0.137, 1);
            borderWidth = 1.5;
            shadowRGB = srgb(0.08, 0.09, 0.08, 1);
            break;
        case LookPlayfulClean:
            fill = srgb(1, 1, 1, 1);
            border = srgb(0.125, 0.161, 0.137, 0.14);
            shadowRGB = srgb(0, 0, 0, 1);
            break;
        case LookPaper:
            fill = srgb(0.980, 0.957, 0.894, 1);
            border = srgb(0.188, 0.161, 0.133, 0.20);
            shadowRGB = srgb(0.094, 0.071, 0.039, 1);
            break;
        case LookMinimalDark:
            fill = srgb(0.149, 0.165, 0.200, 1);
            border = srgb(0.239, 0.263, 0.314, 1);
            shadowRGB = srgb(0, 0, 0, 1);
            break;
        case LookMinimalLight:
            fill = srgb(1, 1, 1, 1);
            border = srgb(0.851, 0.878, 0.910, 1);
            shadowRGB = srgb(0.063, 0.094, 0.157, 1);
            break;
        case LookNotebook:
            fill = srgb(0.984, 0.973, 0.945, 1);
            border = srgb(0.773, 0.749, 0.706, 1);
            shadowRGB = srgb(0.165, 0.125, 0.078, 1);
            break;
    }

    CGFloat sign = dockEdge == NSMinYEdge ? -1.0 : 1.0;
    if (look == LookPlayfulWavy) {
        [[shadowRGB colorWithAlphaComponent:0.62] setFill];
        [[self tagPathWithLength:len atAlong:baseAlong inwardOffset:2.0
                     alongOffset:sign * 1.5 close:YES] fill];
    } else {
        const CGFloat layers[3] = {1.0, 2.0, 3.5};
        const CGFloat alphas[3] = {
            look == LookMinimalDark ? 0.18 : 0.08,
            look == LookMinimalDark ? 0.11 : 0.05,
            look == LookMinimalDark ? 0.05 : 0.025,
        };
        for (NSInteger i = 0; i < 3; i++) {
            [[shadowRGB colorWithAlphaComponent:alphas[i]] setFill];
            [[self tagPathWithLength:len atAlong:baseAlong inwardOffset:layers[i]
                         alongOffset:sign * layers[i] * 0.45 close:YES] fill];
        }
    }

    [fill setFill];
    [[self tagPathWithLength:len atAlong:baseAlong inwardOffset:0 alongOffset:0 close:YES] fill];

    NSBezierPath *stroke = [self tagPathWithLength:len atAlong:baseAlong inwardOffset:0
                                       alongOffset:0 close:NO];
    stroke.lineWidth = borderWidth;
    stroke.lineJoinStyle = NSLineJoinStyleRound;
    stroke.lineCapStyle = NSLineCapStyleButt;
    [border setStroke];
    [stroke stroke];

    NSColor *neutral = srgb(0.533, 0.518, 0.490, 1);
    for (NSInteger i = 0; i < count; i++) {
        NSPoint center = [self tagPoint:baseAlong + len / 2.0 + (i - (count - 1) / 2.0) * 10
                                  inset:7.5];
        NSColor *dot = self.tabs.count ? colorFromArray(self.tabs[i][@"accent"], neutral) : neutral;
        [dot setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(center.x - 2.5, center.y - 2.5, 5, 5)]
            fill];
    }
}

- (void)drawRect:(NSRect)dirtyRect {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    StripLook look = lookFromModel(self.model);
    BOOL isTag = [self.model[@"tag"] boolValue];
    if (!self.expanded) {
        if (isTag)
            [self drawTagWithLook:look atAlong:tagEndPad];
        else
            [self drawBarWithLook:look atAlong:barEndPad];
        return;
    }
    CGFloat p = MAX(0.0, MIN(1.0, self.stripProgress));
    if (p < 1.0) {
        CGFloat markerAlong = [self markerAlongInExpanded];
        CGContextSaveGState(ctx);
        CGContextSetAlpha(ctx, 1.0 - p);
        CGContextBeginTransparencyLayer(ctx, NULL);
        if (isTag)
            [self drawTagWithLook:look atAlong:markerAlong];
        else
            [self drawBarWithLook:look atAlong:markerAlong];
        CGContextEndTransparencyLayer(ctx);
        CGContextRestoreGState(ctx);
    }
    if (p > 0.0) {
        BOOL fading = p < 1.0;
        if (fading) {
            CGFloat slide = depth * (1.0 - p);
            CGContextSaveGState(ctx);
            CGContextSetAlpha(ctx, p);
            CGContextBeginTransparencyLayer(ctx, NULL);
            switch (dockEdge) {
                case NSMaxXEdge: CGContextTranslateCTM(ctx, slide, 0); break;
                case NSMinXEdge: CGContextTranslateCTM(ctx, -slide, 0); break;
                case NSMaxYEdge: CGContextTranslateCTM(ctx, 0, -slide); break;
                case NSMinYEdge: CGContextTranslateCTM(ctx, 0, slide); break;
            }
        }
        for (NSNumber *item in self.paintOrder) {
            NSInteger index = item.integerValue;
            [self drawTabAt:index rect:[self ticketAt:index] look:look];
        }
        [self drawUtilitiesWithLook:look];
        if (fading) {
            CGContextEndTransparencyLayer(ctx);
            CGContextRestoreGState(ctx);
        }
    }
}
@end

// Grab the press while the revealed panel still owns it, before GDK or
// AppKit can redirect it. Construct the GTK window outside the event poll.
static gboolean openGrid(gpointer data) {
    [strip activateItem:(NSInteger)strip.tabs.count + 2];
    return G_SOURCE_REMOVE;
}

static BOOL queueGridPress(NSEvent *event) {
    if (!strip.expanded || event.window != panel ||
        [strip itemAt:event] != (NSInteger)strip.tabs.count + 2) return NO;
    g_idle_add_full(G_PRIORITY_DEFAULT, openGrid, NULL, NULL);
    return YES;
}

static void refreshStripGeometry(void) {
    if (!strip) return;
    strip.cachedHorizWidth = 0;
    NSRect frame = [strip targetFrameForExpanded:strip.expanded];
    if (strip.window && !NSEqualRects(frame, strip.window.frame))
        [strip.window setFrame:frame display:YES];
    [strip updateTrackingAreas];
    [strip positionUndo];
    strip.needsDisplay = YES;
}

void stickies_collapse_strip(bool suppress) {
    if (!strip) return;
    [strip collapseWithSuppress:suppress];
}

void stickies_focus_window(GtkWindow *window) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (strip && GTK_WIDGET(window) != app.note && !strip.editing)
        [strip collapseWithSuppress:YES];
    [app focusEditorWindow:nativeWindow(GTK_WIDGET(window))];
}

void stickies_show_undo(uint64_t noteID) {
    [strip showUndo:noteID];
}

void stickies_set_tabs(const uint8_t *bytes, size_t length) {
    if (!bytes || length == 0 || !strip) return;
    NSData *data = [NSData dataWithBytes:bytes length:length];
    id parsed = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (![parsed isKindOfClass:NSDictionary.class]) return;
    NSDictionary *model = parsed;
    NSString *edge = model[@"edge"];
    BOOL moved = ![strip.model[@"edge"] isEqual:edge] ||
                 ![strip.model[@"offset"] isEqual:model[@"offset"]];
    strip.model = model;
    dockEdge = [edge isEqual:@"left"] ? NSMinXEdge : [edge isEqual:@"top"] ? NSMaxYEdge :
               [edge isEqual:@"bottom"] ? NSMinYEdge : NSMaxXEdge;
    markerOffset = [model[@"offset"] doubleValue];
    if (moved) strip.cachedHorizWidth = 0;
    [strip syncHoverCount];
    if (strip.toast && [strip.toast.contentView isKindOfClass:UndoToastView.class]) {
        UndoToastView *toastView = (UndoToastView *)strip.toast.contentView;
        toastView.look = lookFromModel(model);
        toastView.needsDisplay = YES;
    }
    BOOL hideFullscreen = model[@"hide_fullscreen"] ? [model[@"hide_fullscreen"] boolValue] : YES;
    NSWindowCollectionBehavior behavior = stripCollectionBehavior(hideFullscreen);
    if (panel && panel.collectionBehavior != behavior) panel.collectionBehavior = behavior;
    if (strip.toast && strip.toast.collectionBehavior != behavior)
        strip.toast.collectionBehavior = behavior;
    if (strip.fadingToast && strip.fadingToast.collectionBehavior != behavior)
        strip.fadingToast.collectionBehavior = behavior;
    NSRect frame = [strip targetFrameForExpanded:strip.expanded];
    if (!NSEqualRects(frame, strip.window.frame)) [strip.window setFrame:frame display:YES];
    [strip updateTrackingAreas];
    [strip positionUndo];
    strip.needsDisplay = YES;
    if (!panel.isVisible) [panel orderFrontRegardless];
    if (moved && strip.editing)
        positionWindow(((StickiesApplication *)NSApp).note, NULL, NULL);
}

// Only the shared paper renderer should draw a border and drop shadow.
static void clearFrame(GtkWidget *note) {
    NSWindow *window = nativeWindow(note);
    window.animationBehavior = NSWindowAnimationBehaviorNone;
    window.opaque = NO;
    window.backgroundColor = NSColor.clearColor;
    window.hasShadow = NO;
}

// Store only window geometry in Stickies preferences. Detached
// windows use the stable database ID, never the note title or contents.
static NSString *frameKey(GtkWidget *widget) {
    const char *key = g_object_get_data(G_OBJECT(widget), "stickies-frame-key");
    return key ? [NSString stringWithUTF8String:key] : nil;
}

static void saveFrame(GtkWidget *widget, gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (!app.note || (widget == app.note && app.preparing)) return;
    NSString *key = frameKey(widget);
    if (!key) return;
    NSWindow *window = nativeWindow(widget);
    if (!window || NSIsEmptyRect(window.frame) || [window isMiniaturized]) return;
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    [defaults setObject:NSStringFromRect(window.frame) forKey:key];
    if (widget == app.note && strip.model[@"edge"])
        [defaults setObject:@[strip.model[@"edge"], @(markerOffset)] forKey:@"DockedPlacement"];
}

static NSRect savedFrame(GtkWidget *widget) {
    NSString *value = [NSUserDefaults.standardUserDefaults stringForKey:frameKey(widget)];
    NSRect frame = value ? NSRectFromString(value) : NSZeroRect;
    if (NSIsEmptyRect(frame) || !isfinite(NSMinX(frame)) || !isfinite(NSMinY(frame)) ||
        !isfinite(NSMaxX(frame)) || !isfinite(NSMaxY(frame))) return NSZeroRect;
    return frame;
}

static NSScreen *screenForFrame(NSRect frame, BOOL docked) {
    if (!docked && !NSIsEmptyRect(frame)) {
        NSPoint center = NSMakePoint(NSMidX(frame), NSMidY(frame));
        for (NSScreen *screen in NSScreen.screens)
            if (NSPointInRect(center, screen.frame)) return screen;
    }
    return stripScreen();
}

#if GTK_CHECK_VERSION(4, 24, 0)
// GTK 4.24.2's Mac surface requests a presentation even for layout-only
// frames. GDK marks those skipped as soon as after-paint returns.
typedef struct {
    gulong handler;
    gboolean held;
} FramePresentation;

static void deferPresentation(GdkFrameClock *clock, FramePresentation *frame) {
    if (frame->held || !g_signal_handler_is_connected(clock, frame->handler)) return;
    g_signal_handler_block(clock, frame->handler);
    frame->held = TRUE;
}

static void restorePresentation(GdkFrameClock *clock, FramePresentation *frame) {
    if (!frame->held) return;
    if (g_signal_handler_is_connected(clock, frame->handler))
        g_signal_handler_unblock(clock, frame->handler);
    frame->held = FALSE;
}

static void allowDrawnFrame(GdkFrameClock *clock, FramePresentation *frame) {
    GdkFrameTimings *timings = gdk_frame_clock_get_current_timings(clock);
    if (!timings || gdk_frame_timings_get_result(timings) != GDK_FRAME_PREPARING)
        restorePresentation(clock, frame);
}

static void guardPresentation(GtkWidget *widget, gpointer data) {
    GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(widget));
    GdkFrameClock *clock = gtk_widget_get_frame_clock(widget);
    if (!surface || !clock || g_object_get_data(G_OBJECT(clock), "stickies-presentation")) return;

    // Only the Mac backend connects after-paint with the surface as its data.
    guint signal = g_signal_lookup("after-paint", GDK_TYPE_FRAME_CLOCK);
    gulong handler = g_signal_handler_find(clock, G_SIGNAL_MATCH_ID | G_SIGNAL_MATCH_DATA,
                                           signal, 0, NULL, NULL, surface);
    if (!handler) return;

    FramePresentation *frame = g_new0(FramePresentation, 1);
    frame->handler = handler;
    g_object_set_data_full(G_OBJECT(clock), "stickies-presentation", frame, g_free);
    g_signal_connect(clock, "before-paint", G_CALLBACK(deferPresentation), frame);
    g_signal_connect_after(clock, "paint", G_CALLBACK(allowDrawnFrame), frame);
    // A layout-only cycle can omit paint entirely. Always balance the block.
    g_signal_connect_after(clock, "after-paint", G_CALLBACK(restorePresentation), frame);
}
#endif

// Give GTK the saved size before it allocates the first frame. AppKit owns
// the final origin, which is only reliable after GTK maps the window.
static void watchFrame(GtkWindow *window, char *key) {
    GtkWidget *widget = GTK_WIDGET(window);
    g_object_set_data_full(G_OBJECT(widget), "stickies-frame-key", key, g_free);
    g_signal_connect(window, "unmap", G_CALLBACK(saveFrame), NULL);
#if GTK_CHECK_VERSION(4, 24, 0)
    if (gtk_get_major_version() == 4 && gtk_get_minor_version() == 24 && gtk_get_micro_version() == 2)
        g_signal_connect_after(window, "realize", G_CALLBACK(guardPresentation), NULL);
#endif
    NSRect frame = savedFrame(widget);
    if (NSIsEmptyRect(frame)) return;
    BOOL docked = widget == ((StickiesApplication *)NSApp).note;
    NSScreen *screen = screenForFrame(frame, docked);
    NSRect work = screenWorkRect(screen);
    NSSize size = frame.size;
    if (gtk_widget_has_css_class(widget, "note-window")) {
        size = boundedNoteSize(size, screen, docked);
    } else {
        int minWidth, minHeight;
        gtk_widget_get_size_request(widget, &minWidth, &minHeight);
        size.width = MAX(minWidth, MIN(size.width, NSWidth(work)));
        size.height = MAX(minHeight, MIN(size.height, NSHeight(work)));
    }
    gtk_window_set_default_size(window, (int)size.width, (int)size.height);
}

static gboolean positionWindow(GtkWidget *widget, GdkFrameClock *clock, gpointer data) {
    NSWindow *window = nativeWindow(widget);
    if (!window) return G_SOURCE_REMOVE;
    BOOL note = gtk_widget_has_css_class(widget, "note-window");
    if (note) clearFrame(widget);
    GtkWidget *edge = ((StickiesApplication *)NSApp).note;
    NSRect saved = savedFrame(widget);
    if (!note && NSIsEmptyRect(saved)) return G_SOURCE_REMOVE;
    NSScreen *screen = screenForFrame(saved, widget == edge);
    NSRect work = noteArea(screen, widget == edge);
    NSPoint origin = saved.origin;
    CGFloat width = NSWidth(window.frame), height = NSHeight(window.frame);
    if (widget == edge) {
        // Preserve the last resize along this edge. A new preset takes precedence.
        NSArray *placement = [NSUserDefaults.standardUserDefaults arrayForKey:@"DockedPlacement"];
        if (!placement) placement = @[@"right", @0.5];
        NSSize size = boundedNoteSize(window.frame.size, screen, YES);
        width = size.width;
        height = size.height;
        NSString *edgeName = strip.model[@"edge"] ?: @"right";
        if (NSIsEmptyRect(saved) || ![placement isEqual:@[edgeName, @(markerOffset)]]) {
            origin.x = NSMinX(work) + floor((NSWidth(work) - width) * markerOffset);
            origin.y = NSMaxY(work) - height - floor((NSHeight(work) - height) * markerOffset);
        }
        if (horizontalStrip())
            origin.y = dockEdge == NSMinYEdge ? NSMinY(work) : NSMaxY(work) - height;
        else
            origin.x = dockEdge == NSMinXEdge ? NSMinX(work) : NSMaxX(work) - width;
        if (!NSEqualSizes(size, window.frame.size))
            gtk_window_set_default_size(GTK_WINDOW(widget), (int)width, (int)height);
    } else if (NSIsEmptyRect(saved)) {
        GtkApplication *app = gtk_window_get_application(GTK_WINDOW(widget));
        int others = 0;
        for (GList *w = gtk_application_get_windows(app); w; w = w->next)
            if (w->data != edge && w->data != widget && gtk_widget_has_css_class(w->data, "note-window"))
                others++;
        CGFloat offset = 32 * (others % 5);
        origin.x = floor(NSMidX(work) - width / 2) + offset;
        origin.y = floor(NSMidY(work) - height / 2) - offset;
    }
    origin.x = MAX(NSMinX(work), MIN(origin.x, NSMaxX(work) - width));
    origin.y = MIN(NSMaxY(work) - height, MAX(origin.y, NSMinY(work)));
    if (widget == edge)
        [window setFrame:NSMakeRect(origin.x, origin.y, width, height) display:NO];
    else
        [window setFrameOrigin:origin];
    return G_SOURCE_REMOVE;
}

static void onMap(GtkWidget *note, gpointer data) {
    if (gtk_widget_has_css_class(note, "management")) {
        gtk_widget_add_tick_callback(note, positionWindow, NULL, NULL);
        return;
    }
    clearFrame(note);
    NSWindow *window = nativeWindow(note);
    StickiesApplication *app = (StickiesApplication *)NSApp;
    BOOL preparing = note == app.note && app.preparing;
    window.alphaValue = preparing ? 0 : 1;
    window.ignoresMouseEvents = preparing;
    if (preparing) return;
    if (note == app.note) [strip reveal:YES];
    gtk_widget_add_tick_callback(note, positionWindow, NULL, NULL);
}

static gboolean resumeEditor(gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    GtkWidget *note = GTK_WIDGET(data);
    if (app.note != note || !app.editingRequested || !gtk_widget_get_mapped(note))
        return G_SOURCE_REMOVE;
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && ![front isEqual:NSRunningApplication.currentApplication] &&
        ![front isEqual:app.previousApp]) return G_SOURCE_REMOVE;
    NSWindow *key = NSApp.keyWindow;
    if (key.isVisible && key != nativeWindow(note)) return G_SOURCE_REMOVE;
    gtk_window_present(GTK_WINDOW(note));
    [app focusEditorWindow:nativeWindow(note)];
    return G_SOURCE_REMOVE;
}

// GTK 4.24 on macOS thaws a surface on every map, but only freezes it
// on creation. Retire the hidden surface and its frame clock together.
// The preloaded editor and its buffers stay attached to the GtkWindow.
static void releaseHiddenSurface(GtkWidget *note, gpointer data) {
    if (!gtk_widget_get_visible(note) && gtk_widget_get_realized(note))
        gtk_widget_unrealize(note);
}

static void onUnmap(GtkWidget *window, gpointer data) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (!app.note || app.preparing) return;
    if (window != app.note && gtk_widget_get_mapped(app.note)) {
        // Wait until AppKit finishes resigning the closing window.
        // Keep previousApp for Escape from the still-open editor.
        g_idle_add_full(G_PRIORITY_DEFAULT, resumeEditor, g_object_ref(app.note), g_object_unref);
        return;
    }
    if (window == app.note && strip) {
        if (strip.suppressRevealUntilSettled || ![strip pointerInHitRect])
            [strip collapseWithSuppress:strip.suppressRevealUntilSettled];
        else
            [strip scheduleHide];
    }
    // Do not return focus while All Notes or the edge editor is still open.
    GtkApplication *application = gtk_window_get_application(GTK_WINDOW(app.note));
    if (application) {
        for (GList *w = gtk_application_get_windows(application); w; w = w->next)
            if (w->data != window && gtk_widget_get_mapped(GTK_WIDGET(w->data))) return;
    }
    NSRunningApplication *previous = app.previousApp;
    app.previousApp = nil;
    app.editingRequested = NO;
    if (!previous || previous.terminated) return;
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (front && ![front isEqual:NSRunningApplication.currentApplication] &&
        ![front isEqual:previous]) return;
    [app yieldActivationToApplication:previous];
    [previous activateWithOptions:0];
}

void stickies_watch_detached(GtkWindow *window, uint64_t noteID) {
    watchFrame(window, g_strdup_printf("DetachedFrame.%" G_GUINT64_FORMAT, (guint64)noteID));
    g_signal_connect(window, "map", G_CALLBACK(onMap), NULL);
    g_signal_connect_after(window, "unmap", G_CALLBACK(onUnmap), NULL);
}

void stickies_watch_manager(GtkWindow *window) {
    watchFrame(window, g_strdup("AllNotesFrame"));
    g_signal_connect(window, "map", G_CALLBACK(onMap), NULL);
    g_signal_connect_after(window, "unmap", G_CALLBACK(onUnmap), NULL);
}

void stickies_activate_existing(const char *bundleID) {
    [NSDistributedNotificationCenter.defaultCenter
        postNotificationName:StickiesActivateNotification
                      object:nil
                    userInfo:nil
          deliverImmediately:YES];
    if (!bundleID) return;
    NSString *identifier = [NSString stringWithUTF8String:bundleID];
    if (!identifier.length) return;
    pid_t current = NSRunningApplication.currentApplication.processIdentifier;
    NSArray<NSRunningApplication *> *matches =
        [NSRunningApplication runningApplicationsWithBundleIdentifier:identifier];
    for (NSRunningApplication *app in matches) {
        if (app.processIdentifier != current) {
            [app activateWithOptions:0];
            break;
        }
    }
}

void stickies_show_error(const char *title, const char *detail) {
    StickiesApplication *app = (StickiesApplication *)[StickiesApplication sharedApplication];
    app.editingRequested = YES;
    [app activate];
    NSAlert *alert = [[NSAlert alloc] init];
    alert.alertStyle = NSAlertStyleCritical;
    NSString *message = title ? [NSString stringWithUTF8String:title] : nil;
    alert.messageText = message ?: @"Stickies could not start";
    if (detail && detail[0] != '\0') {
        NSString *informative = [NSString stringWithUTF8String:detail];
        if (informative) alert.informativeText = informative;
    }
    [alert addButtonWithTitle:@"OK"];
    [alert runModal];
}

void stickies_set_note(GtkWindow *note) {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (!note) {
        // Command-Q can shut down GTK without individual close requests.
        if (app.note) {
            GtkApplication *application = gtk_window_get_application(GTK_WINDOW(app.note));
            if (application) {
                for (GList *w = gtk_application_get_windows(application); w; w = w->next)
                    if (gtk_widget_get_mapped(w->data)) saveFrame(w->data, NULL);
            }
        }
        [app removeMenu];
        app.note = NULL;
        [strip invalidateMotion];
        [strip hideUndo];
        [panel orderOut:nil];
        panel = nil;
        strip = nil;
        for (NSInteger i = 0; i < 6; i++) {
            if (edgeIconMasks[i]) {
                CGImageRelease(edgeIconMasks[i]);
                edgeIconMasks[i] = NULL;
            }
        }
        return;
    }
    app.note = GTK_WIDGET(note);
    watchFrame(note, g_strdup("DockedFrame"));
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    gtk_widget_realize(GTK_WIDGET(note));
    clearFrame(GTK_WIDGET(note));
    g_signal_connect(note, "map", G_CALLBACK(onMap), NULL);
    g_signal_connect_after(note, "unmap", G_CALLBACK(onUnmap), NULL);
    g_signal_connect_after(note, "hide", G_CALLBACK(releaseHiddenSurface), NULL);
    panel = [[EdgePanel alloc] initWithContentRect:NSMakeRect(0, 0, barWindowThickness, 44 + 2 * barEndPad)
                                       styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                         backing:NSBackingStoreBuffered defer:NO];
    panel.level = NSFloatingWindowLevel;
    panel.collectionBehavior = stripCollectionBehavior(YES);
    panel.hidesOnDeactivate = NO;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    panel.acceptsMouseMovedEvents = YES;
    strip = [[StickiesStrip alloc] initWithFrame:panel.contentView.bounds];
    panel.contentView = strip;
    [strip updateTrackingAreas];
    [app installMenu];

    GtkWidget *editor = GTK_WIDGET(note);
    GdkFrameClock *clock = gtk_widget_get_frame_clock(editor);
    if (clock && gtk_window_get_child(note)) {
        ((StickiesApplication *)NSApp).preparing = YES;
        NSWindow *window = nativeWindow(editor);
        window.alphaValue = 0;
        window.ignoresMouseEvents = YES;
        g_signal_connect_object(clock, "after-paint", G_CALLBACK(firstPaint), editor, G_CONNECT_AFTER);
        gtk_widget_set_visible(editor, TRUE);
    }
}
