# Mac input

Register the URL handler before opening the first window. Defer cold links
until the project and thread lists arrive. Pairing may fill a form but still
requires confirmation.

Blood 0.0.26 enables the native input method automatically only for one-line
fields. The raw handler takes the first scalar of each key event. Multiline
fields publish their caret and UTF-16 selection with `Window.set_ime_cursor`
so AppKit can commit whole chunks. Keep preedit out of drafts and leave
Return to the input method during composition. The host ignores replacement
ranges, so corrections to earlier text can append. The key-repeat preference
is process-local to avoid duplicate accents.

The composer looks up typed words in `NSSpellChecker.userReplacementsDictionary`
at a space, punctuation or inserted newline. Return that sends uses the visible
text as-is. Undo restores the shortcut and separator together. Check the system
switch and a changed shortcut without restarting the app. On Sequoia the
checker can report enabled even with `NSAutomaticTextReplacementEnabled`
explicitly off, so either setting can veto a substitution.

A Finder file URL takes precedence over a preview. The built-in TIFF conversion
blocks the main queue. Capture the pasteboard name, type and change count
and let the picture worker check them again before decoding. Reject images
over 64 megapixels and TIFF data over 256 MiB. The PNG must fit the 20 MiB
file limit and 50 MiB message limit. Stage local files first. A workspace
mention is a remote path and must never open a matching file on this Mac.

## Manual checks

With a disposable profile and a separate test bundle, check cold and warm URL delivery,
the focused window’s menus, Quit and held ⌘Q, changing System appearance and the Window
menu title. Check spelling suggestions in composer prose and exclusion of code spans.
Leave Learn Spelling for a word the user wants to keep. Verify focus and announcements
in a VoiceOver session. No default handler, dictionary or accessibility setting changes
are required for the scripted checks.
