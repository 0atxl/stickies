#import <AppKit/AppKit.h>
#import <Carbon/Carbon.h>
#import <ServiceManagement/ServiceManagement.h>
#include <stdbool.h>
#include <math.h>
#include <gtk/gtk.h>
#include <gdk/macos/gdkmacos.h>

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

static const CGFloat depth = 22, stripWidth = 30;
static const CGFloat classicLength = 72, classicPitch = 75;
static const CGFloat stackedLength = 84, stackedPitch = 78, stackInset = 18;
static NSRectEdge dockEdge = NSMaxXEdge;
static CGFloat markerOffset = 0.5;

static BOOL horizontalStrip(void) {
    return dockEdge == NSMinYEdge || dockEdge == NSMaxYEdge;
}

static NSRect noteArea(NSScreen *screen, BOOL docked) {
    NSRect work = screen.visibleFrame;
    if (!docked) return work;
    NSRect stripArea, available;
    NSDivideRect(work, &stripArea, &available, stripWidth + 6, dockEdge);
    return available;
}

static NSSize boundedNoteSize(NSSize size, NSScreen *screen, BOOL docked) {
    NSRect work = noteArea(screen, docked);
    CGFloat maxW = MIN(maximumNote.width, MIN(NSWidth(screen.frame) - 48, NSWidth(work)));
    CGFloat maxH = MIN(maximumNote.height, MIN(NSHeight(screen.frame) - 48, NSHeight(work)));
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
    NSScreen *screen = window.screen ?: NSScreen.mainScreen;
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

static gboolean runCommand(gpointer data);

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
}

- (void)removeMenu {
    [NSAppleEventManager.sharedAppleEventManager removeEventHandlerForEventClass:kCoreEventClass
        andEventID:kAEQuitApplication];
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

static CGFloat toolsStart(NSDictionary *model) {
    NSUInteger count = [model[@"tabs"] count];
    if (count && [model[@"stacked"] boolValue])
        return 2 * stackInset + (count - 1) * stackedPitch + stackedLength;
    return 4 + count * classicPitch;
}

// Offset zero is left or top. The visible frame excludes the menu bar and Dock.
static NSRect edgeFrame(BOOL expanded, NSDictionary *model) {
    NSRect screen = NSScreen.screens.firstObject.visibleFrame;
    BOOL tag = [model[@"tag"] boolValue];
    NSInteger count = [model[@"tabs"] count];
    CGFloat length = expanded ? toolsStart(model) + 3 * depth + 6 :
                     tag ? MAX(1, count) * 10 + 22 : 44;
    CGFloat thickness = expanded ? stripWidth : tag ? 16 : 11;
    CGFloat span = horizontalStrip() ? NSWidth(screen) : NSHeight(screen);
    CGFloat start = 18 + floor(MAX(0, span - length - 36) * markerOffset);
    if (horizontalStrip()) {
        CGFloat y = dockEdge == NSMinYEdge ? NSMinY(screen) : NSMaxY(screen) - thickness;
        return NSMakeRect(NSMinX(screen) + start, y, length, thickness);
    }
    CGFloat x = dockEdge == NSMinXEdge ? NSMinX(screen) : NSMaxX(screen) - thickness;
    return NSMakeRect(x, NSMaxY(screen) - start - length, thickness, length);
}

@interface StickiesStrip : NSView
@property(nonatomic, copy) NSDictionary *model;
@property(nonatomic) BOOL expanded;
@property(nonatomic) NSInteger hovered;
@property(nonatomic) CGFloat hoverPosition;
@property(nonatomic, strong) EdgePanel *toast;
@property(nonatomic, strong) NSTimer *expiry;
@property(nonatomic) uint64_t deletedID;
- (void)hideUndo;
- (void)showUndo:(uint64_t)noteID;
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

static NSColor *tabColor(NSDictionary *tab) {
    NSArray<NSNumber *> *rgb = tab[@"color"];
    return [NSColor colorWithSRGBRed:rgb[0].doubleValue green:rgb[1].doubleValue
                                blue:rgb[2].doubleValue alpha:1];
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

- (void)positionUndo {
    if (!self.toast) return;
    NSRect frame = self.window.frame;
    NSRect work = NSScreen.screens.firstObject.visibleFrame;
    NSSize size = self.toast.frame.size;
    CGFloat x = NSMidX(frame) - size.width / 2;
    CGFloat y = NSMidY(frame) - size.height / 2;
    // Leave room for the expanded strip even while only the marker is visible.
    CGFloat inset = stripWidth + 8;
    switch (dockEdge) {
        case NSMinXEdge: x = NSMinX(work) + inset; break;
        case NSMaxXEdge: x = NSMaxX(work) - inset - size.width; break;
        case NSMinYEdge: y = NSMinY(work) + inset; break;
        case NSMaxYEdge: y = NSMaxY(work) - inset - size.height; break;
    }
    x = MAX(NSMinX(work), MIN(x, NSMaxX(work) - size.width));
    y = MAX(NSMinY(work), MIN(y, NSMaxY(work) - size.height));
    [self.toast setFrameOrigin:NSMakePoint(floor(x), floor(y))];
}

- (void)hideUndo {
    [self.expiry invalidate];
    self.expiry = nil;
    [self.toast orderOut:nil];
    self.toast = nil;
}

- (void)restoreNote:(id)sender {
    uint64_t noteID = self.deletedID;
    [self hideUndo];
    activateNoteAction("undo-delete", g_variant_new_uint64(noteID));
}

- (void)showUndo:(uint64_t)noteID {
    [self hideUndo];
    self.deletedID = noteID;
    EdgePanel *toast = [[EdgePanel alloc] initWithContentRect:NSMakeRect(0, 0, 182, 42)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    toast.level = NSFloatingWindowLevel;
    toast.hidesOnDeactivate = NO;
    toast.opaque = NO;
    toast.backgroundColor = NSColor.clearColor;
    NSBox *box = [[NSBox alloc] initWithFrame:toast.contentView.bounds];
    box.boxType = NSBoxCustom;
    box.titlePosition = NSNoTitle;
    box.contentViewMargins = NSZeroSize;
    box.cornerRadius = 14;
    box.borderWidth = 0;
    box.fillColor = NSColor.windowBackgroundColor;
    NSTextField *label = [NSTextField labelWithString:@"Note deleted"];
    [label sizeToFit];
    [label setFrameOrigin:NSMakePoint(14, 13)];
    NSButton *undo = [NSButton buttonWithTitle:@"Undo" target:self action:@selector(restoreNote:)];
    undo.frame = NSMakeRect(108, 6, 66, 30);
    [box.contentView addSubview:label];
    [box.contentView addSubview:undo];
    toast.contentView = box;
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
        [strip hideUndo];
    }];
}

- (void)reveal:(BOOL)expanded {
    BOOL opening = expanded && !self.expanded;
    self.expanded = expanded;
    self.hovered = -1;
    self.hoverPosition = NAN;
    NSRect frame = edgeFrame(expanded, self.model);
    if (!NSEqualRects(frame, self.window.frame)) [self.window setFrame:frame display:YES];
    [self positionUndo];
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
    if (!isfinite(self.hoverPosition)) return 0;
    CGFloat distance = MIN(1.0, fabs(i - self.hoverPosition) / 1.5);
    return 0.12 * (1 + cos(M_PI * distance));
}

- (NSRect)ticketAt:(NSInteger)i {
    if (![self.model[@"stacked"] boolValue]) {
        CGFloat pull = [self selectedTab:i] || i == self.hovered ? 4 : 0;
        return [self rectAt:4 + i * classicPitch length:classicLength thickness:depth + pull];
    }
    CGFloat position = stackInset + i * stackedPitch;
    // Split extra length between the two ends, preserving six points of overlap.
    for (NSInteger j = 0; j < (NSInteger)self.tabs.count; j++)
        position += (j < i ? 0.5 : -0.5) * stackedLength * [self growth:j];
    CGFloat scale = 1 + [self growth:i];
    return [self rectAt:position length:stackedLength * scale thickness:depth * scale];
}

// Paint from the outside in. Use the same order when picking overlapping tabs.
- (NSArray<NSNumber *> *)paintOrder {
    NSMutableArray *order = [NSMutableArray array];
    NSInteger first = 0, last = (NSInteger)self.tabs.count - 1;
    while (first <= last) {
        if (isfinite(self.hoverPosition) && self.hoverPosition - first < last - self.hoverPosition)
            [order addObject:@(last--)];
        else
            [order addObject:@(first++)];
    }
    return order;
}

- (NSInteger)itemAt:(NSEvent *)event {
    NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat along = horizontalStrip() ? point.x : point.y;
    CGFloat tools = toolsStart(self.model);
    if (along >= tools && along < tools + 3 * depth &&
        NSPointInRect(point, [self rectAt:tools length:3 * depth thickness:stripWidth - 2]))
        return self.tabs.count + (NSInteger)((along - tools) / depth);
    // Keep the original full-depth click targets for Classic tabs.
    if (![self.model[@"stacked"] boolValue]) {
        if (along < 4 || along >= tools ||
            !NSPointInRect(point, [self rectAt:4 length:tools - 4 thickness:stripWidth - 2]))
            return -1;
        NSInteger index = (NSInteger)((along - 4) / classicPitch);
        return along - 4 - index * classicPitch < classicLength ? index : -1;
    }
    for (NSNumber *item in [self.paintOrder reverseObjectEnumerator]) {
        NSInteger i = item.integerValue;
        if (NSPointInRect(point, [self ticketAt:i])) return i;
    }
    return -1;
}

- (void)mouseEntered:(NSEvent *)event {
    if (!self.editing) [(StickiesApplication *)NSApp rememberFrontmostApp];
    if (!self.expanded && [self.model[@"hover"] boolValue]) [self reveal:YES];
}
- (void)mouseMoved:(NSEvent *)event {
    if (!self.expanded) return;
    BOOL stacked = [self.model[@"stacked"] boolValue];
    if (stacked) {
        NSPoint point = [self convertPoint:event.locationInWindow fromView:nil];
        CGFloat along = horizontalStrip() ? point.x : point.y;
        NSInteger count = self.tabs.count;
        CGFloat pos = (along - stackInset - stackedLength / 2) / stackedPitch;
        self.hoverPosition = count && along >= stackInset &&
            along < toolsStart(self.model) - stackInset ? MAX(0, MIN(count - 1, pos)) : NAN;
    }
    NSInteger item = [self itemAt:event];
    if (stacked || self.hovered != item) {
        self.hovered = item;
        self.needsDisplay = YES;
    }
}
- (void)mouseExited:(NSEvent *)event {
    if (NSPointInRect(NSEvent.mouseLocation, self.window.frame)) return;
    self.hovered = -1;
    self.hoverPosition = NAN;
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
    } else if (tool < 3) {
        const char *actions[] = {"new", "search", "all"};
        activateNoteAction(actions[tool], NULL);
    }
}

- (void)drawTicket:(NSRect)rect color:(NSColor *)color ink:(NSColor *)ink {
    // Extend past the screen to keep the two attached corners square.
    if (horizontalStrip()) {
        if (dockEdge == NSMaxYEdge) rect.origin.y -= 16;
        rect.size.height += 16;
    } else {
        if (dockEdge == NSMinXEdge) rect.origin.x -= 16;
        rect.size.width += 16;
    }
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

// Map a single flared tag shape to the four screen edges.
- (NSPoint)tagPoint:(CGFloat)along inset:(CGFloat)inset {
    if (horizontalStrip())
        return NSMakePoint(along, dockEdge == NSMinYEdge ? NSHeight(self.bounds) - inset : inset);
    return NSMakePoint(dockEdge == NSMinXEdge ? inset : NSWidth(self.bounds) - inset, along);
}

- (void)drawTag {
    CGFloat end = horizontalStrip() ? NSWidth(self.bounds) : NSHeight(self.bounds);
    NSBezierPath *tag = [NSBezierPath bezierPath];
    [tag moveToPoint:[self tagPoint:0 inset:0]];
    [tag curveToPoint:[self tagPoint:12 inset:15]
        controlPoint1:[self tagPoint:6 inset:0] controlPoint2:[self tagPoint:3 inset:15]];
    [tag lineToPoint:[self tagPoint:end - 12 inset:15]];
    [tag curveToPoint:[self tagPoint:end inset:0]
        controlPoint1:[self tagPoint:end - 3 inset:15] controlPoint2:[self tagPoint:end - 6 inset:0]];
    [NSColor.windowBackgroundColor setFill];
    [tag fill];
    [NSColor.separatorColor setStroke];
    [tag stroke];
    NSInteger count = MAX(1, (NSInteger)self.tabs.count);
    for (NSInteger i = 0; i < count; i++) {
        NSPoint center = [self tagPoint:end / 2 + (i - (count - 1) / 2.0) * 10 inset:7.5];
        NSColor *color = self.tabs.count ? tabColor(self.tabs[i]) : NSColor.secondaryLabelColor;
        [color setFill];
        [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(center.x - 2.5, center.y - 2.5, 5, 5)] fill];
    }
}

- (void)drawRect:(NSRect)dirtyRect {
    NSColor *ink = [NSColor colorWithSRGBRed:0.125 green:0.161 blue:0.137 alpha:1];
    if (!self.expanded) {
        if ([self.model[@"tag"] boolValue]) {
            [self drawTag];
            return;
        }
        NSRect rect = [self rectAt:4 length:36 thickness:9];
        rect = horizontalStrip() ? NSInsetRect(rect, 0, 3) : NSInsetRect(rect, 3, 0);
        NSBezierPath *bar = [NSBezierPath bezierPathWithRoundedRect:rect xRadius:1.5 yRadius:1.5];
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
    for (NSNumber *item in self.paintOrder) {
        NSInteger index = item.integerValue;
        NSDictionary *tab = self.tabs[index];
        NSRect ticket = [self ticketAt:index];
        NSColor *fill = tabColor(tab);
        BOOL stacked = [self.model[@"stacked"] boolValue];
        if (stacked && [self selectedTab:index])
            fill = [fill blendedColorWithFraction:0.18 ofColor:ink];
        [self drawTicket:ticket color:fill ink:ink];
        CGFloat length = stacked ? stackedLength : classicLength;
        [NSGraphicsContext saveGraphicsState];
        NSAffineTransform *turn = [NSAffineTransform transform];
        [turn translateXBy:NSMidX(ticket) yBy:NSMidY(ticket)];
        if (!horizontalStrip()) [turn rotateByDegrees:dockEdge == NSMinXEdge ? -90 : 90];
        if (stacked) [turn scaleBy:1 + [self growth:index]];
        [turn concat];
        [tab[@"title"] drawInRect:NSMakeRect(6 - length / 2, -6.5, length - 12, 13)
                  withAttributes:@{NSFontAttributeName:font, NSForegroundColorAttributeName:ink,
                                   NSKernAttributeName:@0.4, NSParagraphStyleAttributeName:style}];
        [NSGraphicsContext restoreGraphicsState];
    }
    CGFloat along = toolsStart(self.model);
    NSInteger index = self.tabs.count;
    NSRect tools = [self rectAt:along length:3 * depth thickness:depth];
    [self drawTicket:tools color:NSColor.whiteColor ink:ink];
    for (NSString *name in @[@"plus", @"magnifyingglass", @"square.grid.2x2"]) {
        NSRect button = [self rectAt:along length:depth thickness:depth];
        if (self.hovered == index) {
            [[ink colorWithAlphaComponent:0.09] setFill];
            [[NSBezierPath bezierPathWithRoundedRect:NSInsetRect(button, 2, 2)
                                             xRadius:7 yRadius:7] fill];
        }
        NSImage *icon = [NSImage imageWithSystemSymbolName:name accessibilityDescription:nil];
        NSImageSymbolConfiguration *tint = [NSImageSymbolConfiguration configurationWithHierarchicalColor:ink];
        icon = [icon imageWithSymbolConfiguration:tint];
        [icon drawInRect:NSInsetRect(button, 4.5, 4.5) fromRect:NSZeroRect
               operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:YES hints:nil];
        along += depth;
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
    StickiesApplication *app = (StickiesApplication *)NSApp;
    if (GTK_WIDGET(window) != app.note && !strip.editing)
        [strip reveal:NO];
    [app focusEditorWindow:nativeWindow(GTK_WIDGET(window))];
}

static gboolean positionWindow(GtkWidget *widget, GdkFrameClock *clock, gpointer data);

void stickies_show_undo(uint64_t noteID) {
    [strip showUndo:noteID];
}

void stickies_set_tabs(const uint8_t *bytes, size_t length) {
    NSData *data = [NSData dataWithBytes:bytes length:length];
    NSDictionary *model = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    NSString *edge = model[@"edge"];
    BOOL moved = ![strip.model[@"edge"] isEqual:edge] ||
                 ![strip.model[@"offset"] isEqual:model[@"offset"]];
    strip.model = model;
    dockEdge = [edge isEqual:@"left"] ? NSMinXEdge : [edge isEqual:@"top"] ? NSMaxYEdge :
               [edge isEqual:@"bottom"] ? NSMinYEdge : NSMaxXEdge;
    markerOffset = [model[@"offset"] doubleValue];
    [strip reveal:strip.expanded];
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
    NSUserDefaults *defaults = NSUserDefaults.standardUserDefaults;
    [defaults setObject:NSStringFromRect(window.frame) forKey:key];
    if (widget == app.note && strip.model)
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
    return NSScreen.screens.firstObject;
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
    NSRect work = screen.visibleFrame;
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
        if (NSIsEmptyRect(saved) || ![placement isEqual:@[strip.model[@"edge"], @(markerOffset)]]) {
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
        [strip hideUndo];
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
    g_signal_connect_after(note, "hide", G_CALLBACK(releaseHiddenSurface), NULL);
    panel = [[EdgePanel alloc] initWithContentRect:edgeFrame(NO, nil)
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
