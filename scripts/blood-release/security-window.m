// Observe window owners only. No screen capture, accessibility access or dialog interaction.
#import <Cocoa/Cocoa.h>
#import <Security/Security.h>

// SecItem does not expose whether the default file keychain starts locked.
int main(int argc, char **argv) {
    if (argc == 2) {
        SecKeychainStatus status;
        if (SecKeychainGetStatus(NULL, &status)) return 2;
        return (status & kSecUnlockStateStatus) ? 0 : 1;
    }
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
