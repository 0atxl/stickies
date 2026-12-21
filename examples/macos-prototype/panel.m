#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#include <gtk/gtk.h>
#include <gdk/macos/gdkmacos.h>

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

static NSSize boundedNoteSize(NSSize size, NSScreen *screen, CGFloat right) {
    NSRect work = screen.visibleFrame;
    CGFloat maxW = MIN(maximumNote.width, MIN(NSWidth(screen.frame) - 48, right - NSMinX(work)));
    CGFloat maxH = MIN(maximumNote.height, MIN(NSHeight(screen.frame) - 48, NSHeight(work)));
    return NSMakeSize(MAX(minimumNote.width, MIN(maxW, size.width)),
                      MAX(minimumNote.height, MIN(maxH, size.height)));
}

// Use screen coordinates throughout a drag. The window itself moves when
// dragging the lower-left corner of the right-edge editor.
static void dragNote(GtkWidget *grip, GtkWidget *edge, NSRect start, NSPoint origin) {
    if (!gtk_widget_get_mapped(grip)) return;
    GtkWidget *note = GTK_WIDGET(gtk_widget_get_root(grip));
    NSWindow *window = nativeWindow(note);
    if (!window) return;
    NSPoint point = NSEvent.mouseLocation;
    CGFloat dx = round(point.x - origin.x), dy = round(point.y - origin.y);
    NSScreen *screen = window.screen ?: NSScreen.mainScreen;
    NSRect work = screen.visibleFrame;
    if (gtk_widget_has_css_class(grip, "note-drag-handle")) {
        // Keep the title grip reachable on the current display.
        CGFloat x = MIN(NSMaxX(work) - NSWidth(start) / 2 - 20,
                        MAX(NSMinX(work) - NSWidth(start) / 2 + 20, NSMinX(start) + dx));
        CGFloat top = MIN(NSMaxY(work), MAX(NSMinY(work) + 28, NSMaxY(start) + dy));
        [window setFrameOrigin:NSMakePoint(x, top - NSHeight(start))];
        return;
    }
    NSSize size = NSMakeSize(NSWidth(start) + (note == edge ? -dx : dx), NSHeight(start) - dy);
    size = boundedNoteSize(size, screen, note == edge ? NSMaxX(start) : NSMaxX(work));
    CGFloat width = size.width, height = size.height;
    // Slide the frame only when growing it would strand the resize grip.
    CGFloat x = note == edge ? NSMaxX(start) - width : MIN(NSMinX(start), NSMaxX(work) - width);
    CGFloat y = MAX(NSMinY(work), NSMaxY(start) - height);
    NSRect frame = NSMakeRect(x, y, width, height);
    if (NSEqualRects(frame, window.frame)) return;
    gtk_window_set_default_size(GTK_WINDOW(note), (int)width, (int)height);
    [window setFrame:frame display:NO];
}

static gboolean runCommand(gpointer data);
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
        if (!target) return event;
        pressed = g_object_ref(target);
        dragging = gtk_widget_has_css_class(target, "prototype-resize") ||
                   gtk_widget_has_css_class(target, "note-drag-handle");
        if (dragging) {
            dragFrame = event.window.frame;
            dragOrigin = [event.window convertPointToScreen:event.locationInWindow];
        }
        if (dragging || GTK_IS_LIST_BOX_ROW(target))
            [event.window makeKeyAndOrderFront:nil];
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
        g_clear_object(&pressed);
        return nil;
    }
    return event;
}

- (void)chooseCommand:(NSMenuItem *)item {
    // Let AppKit finish tracking the menu before GTK presents a window.
    g_idle_add_full(G_PRIORITY_DEFAULT, runCommand, g_strdup([item.representedObject UTF8String]), g_free);
}

- (void)installMenu {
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
}

- (void)removeMenu {
    if (hotKey) UnregisterEventHotKey(hotKey);
    if (hotKeyHandler) RemoveEventHandler(hotKeyHandler);
    [NSStatusBar.systemStatusBar removeStatusItem:statusItem];
    statusItem = nil;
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

// Keep the window as small as the idle hit area until the strip is revealed.
static const CGFloat tabPitch = 75, tabHeight = 72, depth = 22, stripWidth = 30;
static NSRect edgeFrame(BOOL expanded, NSUInteger count) {
    NSRect screen = NSScreen.screens.firstObject.visibleFrame;
    NSSize size = expanded ? NSMakeSize(stripWidth, count * tabPitch + 3 * depth + 10)
                           : NSMakeSize(11, 44);
    return NSMakeRect(NSMaxX(screen) - size.width, floor(NSMidY(screen) - size.height / 2),
                      size.width, size.height);
}

@interface StickiesStrip : NSView
@property(nonatomic, copy) NSDictionary *model;
@property(nonatomic) BOOL expanded;
@property(nonatomic) NSInteger hovered;
- (void)reveal:(BOOL)expanded;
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
    app.editingRequested = YES;
    [app activate];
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
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (NSArray *)tabs { return self.model[@"tabs"]; }
- (BOOL)editing {
    StickiesApplication *app = (StickiesApplication *)NSApp;
    return !app.preparing && app.note && gtk_widget_get_mapped(app.note);
}

- (void)reveal:(BOOL)expanded {
    BOOL opening = expanded && !self.expanded;
    self.expanded = expanded;
    self.hovered = -1;
    NSRect frame = edgeFrame(expanded, self.tabs.count);
    if (!NSEqualRects(frame, self.window.frame)) [self.window setFrame:frame display:YES];
    if (opening && [self.model[@"motion"] boolValue] &&
        !NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion) {
        self.alphaValue = 0.35;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.12;
            [[self animator] setAlphaValue:1.0];
        } completionHandler:nil];
    }
    self.needsDisplay = YES;
}

- (NSInteger)itemAt:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat y = point.y - 4;
    CGFloat tools = self.tabs.count * tabPitch;
    if (y < 0 || y >= tools + 3 * depth || point.x < 2) return -1;
    if (y >= tools) return self.tabs.count + (NSInteger)((y - tools) / depth);
    NSInteger index = (NSInteger)(y / tabPitch);
    return y - index * tabPitch < tabHeight ? index : -1;
}

- (void)mouseEntered:(NSEvent *)event {
    if (!self.editing) [(StickiesApplication *)NSApp rememberFrontmostApp];
    if (!self.expanded && [self.model[@"hover"] boolValue]) [self reveal:YES];
}
- (void)mouseMoved:(NSEvent *)event {
    if (!self.expanded) return;
    NSInteger item = [self itemAt:event];
    if (self.hovered != item) {
        self.hovered = item;
        self.needsDisplay = YES;
    }
}
- (void)mouseExited:(NSEvent *)event {
    if (NSPointInRect(NSEvent.mouseLocation, self.window.frame)) return;
    self.hovered = -1;
    if (self.expanded && !self.editing) [self reveal:NO];
    self.needsDisplay = YES;
}

- (void)mouseDown:(NSEvent *)event {
    if (!self.expanded) {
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
    } else {
        const char *actions[] = {"new", "search", "all"};
        activateNoteAction(actions[tool], NULL);
    }
}

- (void)drawTicket:(NSRect)rect color:(NSColor *)color ink:(NSColor *)ink {
    // Extend past the screen to keep the two attached corners square.
    rect.size.width += 16;
    BOOL wavy = [self.model[@"wavy"] boolValue];
    CGFloat radius = wavy ? 12 : 16;
    NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:rect xRadius:radius yRadius:radius];
    [NSGraphicsContext saveGraphicsState];
    NSShadow *shadow = [NSShadow new];
    shadow.shadowOffset = NSMakeSize(-2, -2);
    shadow.shadowColor = [ink colorWithAlphaComponent:wavy ? 0.64 : 0.22];
    shadow.shadowBlurRadius = wavy ? 0 : 5;
    [shadow set];
    [color setFill];
    [path fill];
    [NSGraphicsContext restoreGraphicsState];
    if (wavy) {
        [ink setStroke];
        path.lineWidth = 1.5;
        [path stroke];
    }
}

- (void)drawRect:(NSRect)dirtyRect {
    NSColor *ink = [NSColor colorWithSRGBRed:0.125 green:0.161 blue:0.137 alpha:1];
    if (!self.expanded) {
        NSBezierPath *bar = [NSBezierPath bezierPathWithRoundedRect:NSMakeRect(5, 4, 3, 36)
                                                           xRadius:1.5 yRadius:1.5];
        [[NSColor colorWithWhite:1 alpha:0.86] setFill];
        [bar fill];
        [[ink colorWithAlphaComponent:0.30] setStroke];
        [bar stroke];
        return;
    }
    NSMutableParagraphStyle *style = [NSMutableParagraphStyle new];
    style.alignment = NSTextAlignmentCenter;
    style.lineBreakMode = NSLineBreakByTruncatingTail;
    NSFont *font = [NSFont fontWithName:@"Inter-SemiBold" size:10] ?:
                   [NSFont systemFontOfSize:10 weight:NSFontWeightSemibold];
    CGFloat y = 4;
    NSInteger index = 0;
    for (NSDictionary *tab in self.tabs) {
        BOOL selected = self.editing && [tab[@"id"] isEqual:self.model[@"current"]];
        CGFloat width = depth + (selected || index == self.hovered ? 4 : 0);
        CGFloat x = stripWidth - width;
        NSArray<NSNumber *> *rgb = tab[@"color"];
        NSColor *fill = [NSColor colorWithSRGBRed:rgb[0].doubleValue green:rgb[1].doubleValue
                                             blue:rgb[2].doubleValue alpha:1];
        [self drawTicket:NSMakeRect(x, y, width, tabHeight) color:fill ink:ink];
        [NSGraphicsContext saveGraphicsState];
        NSAffineTransform *turn = [NSAffineTransform transform];
        [turn translateXBy:x + width / 2 + 6.5 yBy:y + 6];
        [turn rotateByDegrees:90];
        [turn concat];
        [tab[@"title"] drawInRect:NSMakeRect(0, 0, tabHeight - 12, 13)
                  withAttributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:ink,
                                   NSKernAttributeName:@0.4, NSParagraphStyleAttributeName:style}];
        [NSGraphicsContext restoreGraphicsState];
        y += tabPitch;
        index++;
    }
    CGFloat x = stripWidth - depth;
    [self drawTicket:NSMakeRect(x, y, depth, 3 * depth) color:NSColor.whiteColor ink:ink];
    for (NSString *name in @[@"plus", @"magnifyingglass", @"square.grid.2x2"]) {
        if (self.hovered == index) {
            [[ink colorWithAlphaComponent:0.09] setFill];
            [[NSBezierPath bezierPathWithRoundedRect:NSMakeRect(x + 2, y + 2, 18, 18)
                                             xRadius:7 yRadius:7] fill];
        }
        NSImage *icon = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        NSImageSymbolConfiguration *tint = [NSImageSymbolConfiguration configurationWithHierarchicalColor:ink];
        icon = [icon imageWithSymbolConfiguration:tint];
        [icon drawInRect:NSMakeRect(x + 5, y + 5, 13, 13) fromRect:NSZeroRect
               operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:nil];
        y += depth;
        index++;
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

void stickies_focus_window(GtkWindow *window) {
    if (GTK_WIDGET(window) != ((StickiesApplication *)NSApp).note && !strip.editing)
        [strip reveal:NO];
    [nativeWindow(GTK_WIDGET(window)) makeKeyAndOrderFront:nil];
}

void stickies_set_tabs(const uint8_t *bytes, size_t length) {
    NSData *data = [NSData dataWithBytes:bytes length:length];
    strip.model = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    [strip reveal:strip.expanded];
}

// Only the shared paper renderer should draw a border and drop shadow.
static void clearFrame(GtkWidget *note) {
    NSWindow *window = nativeWindow(note);
    window.animationBehavior = NSWindowAnimationBehaviorNone;
    window.opaque = NO;
    window.backgroundColor = NSColor.clearColor;
    window.hasShadow = NO;
}

// Store only window geometry in the prototype's preferences. Detached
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
    [NSUserDefaults.standardUserDefaults setObject:NSStringFromRect(window.frame) forKey:key];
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
    return NSScreen.screens.firstObject;
}

// Give GTK the saved size before it allocates the first frame. AppKit owns
// the final origin, which is only reliable after GTK maps the window.
static void watchFrame(GtkWindow *window, char *key) {
    GtkWidget *widget = GTK_WIDGET(window);
    g_object_set_data_full(G_OBJECT(widget), "stickies-frame-key", key, g_free);
    g_signal_connect(window, "unmap", G_CALLBACK(saveFrame), NULL);
    NSRect frame = savedFrame(widget);
    if (NSIsEmptyRect(frame)) return;
    BOOL docked = widget == ((StickiesApplication *)NSApp).note;
    NSScreen *screen = screenForFrame(frame, docked);
    NSRect work = screen.visibleFrame;
    NSSize size = frame.size;
    if (gtk_widget_has_css_class(widget, "note-window")) {
        CGFloat right = NSMaxX(work) - (docked ? stripWidth + 6 : 0);
        size = boundedNoteSize(size, screen, right);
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
    NSRect work = screenForFrame(saved, widget == edge).visibleFrame;
    NSPoint origin = saved.origin;
    CGFloat width = NSWidth(window.frame), height = NSHeight(window.frame);
    if (widget == edge) {
        origin.x = NSMaxX(work) - stripWidth - 6 - width;
        if (NSIsEmptyRect(saved)) origin.y = floor(NSMidY(work) - height / 2);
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
    [app activate];
    gtk_window_present(GTK_WINDOW(note));
    [nativeWindow(note) makeKeyAndOrderFront:nil];
    return G_SOURCE_REMOVE;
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
    if (window == app.note) [strip reveal:NO];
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
        [panel orderOut:nil];
        panel = nil;
        strip = nil;
        return;
    }
    app.note = GTK_WIDGET(note);
    watchFrame(note, g_strdup("DockedFrame"));
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    gtk_widget_realize(GTK_WIDGET(note));
    clearFrame(GTK_WIDGET(note));
    g_signal_connect(note, "map", G_CALLBACK(onMap), NULL);
    g_signal_connect_after(note, "unmap", G_CALLBACK(onUnmap), NULL);
    panel = [[EdgePanel alloc] initWithContentRect:edgeFrame(NO, 0)
                                       styleMask:NSWindowStyleMaskBorderless
                                         backing:NSBackingStoreBuffered defer:NO];
    panel.level = NSFloatingWindowLevel;
    panel.hidesOnDeactivate = NO;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = NO;
    panel.acceptsMouseMovedEvents = YES;
    strip = [[StickiesStrip alloc] initWithFrame:panel.contentView.bounds];
    [strip addTrackingArea:[[NSTrackingArea alloc] initWithRect:NSZeroRect
        options:NSTrackingMouseEnteredAndExited | NSTrackingMouseMoved |
                NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:strip userInfo:nil]];
    panel.contentView = strip;
    [panel orderFrontRegardless];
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
