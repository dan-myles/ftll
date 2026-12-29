// Observe window owners only. No screen capture, accessibility access or dialog interaction.
#import <Cocoa/Cocoa.h>

int main(void) {
    @autoreleasepool {
        NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, 0));
        if (!windows.count) return 2;
        for (NSDictionary *window in windows) {
            NSString *owner = window[(id)kCGWindowOwnerName];
            if ([owner isEqualToString:@"SecurityAgent"] ||
                [owner isEqualToString:@"SecurityAgentHelper"] ||
                [owner hasPrefix:@"LocalAuthentication"]) return 0;
        }
        return 1;
    }
}
