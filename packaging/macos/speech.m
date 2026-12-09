// The Objective-C half of the macOS speech bridge; src/speech.rs holds the
// Rust half.
//
// AppKit is Objective-C and this crate carries no Objective-C toolchain of its
// own, so build.rs compiles this one file and links it into the executable. The
// synthesiser lives in the process and is only ever touched on the main queue,
// where AppKit expects it. Announcements and stops are dispatched in order, and
// they share the one instance, so a new line cuts the old one short instead of
// talking over it.

#import <AppKit/AppKit.h>

static NSSpeechSynthesizer *clannad_speaker = nil;

static NSSpeechSynthesizer *clannad_shared_speaker(void)
{
    if (clannad_speaker == nil)
        clannad_speaker = [[NSSpeechSynthesizer alloc] init];

    return clannad_speaker;
}

void clannad_macos_speech_speak(const char *text, float words_per_minute, float volume)
{
    if (text == NULL || text[0] == '\0')
        return;

    NSString *line = [NSString stringWithUTF8String:text];
    if (line.length == 0)
        return;

    dispatch_async(dispatch_get_main_queue(), ^{
        NSSpeechSynthesizer *speaker = clannad_shared_speaker();
        [speaker stopSpeaking];
        [speaker setRate:words_per_minute];
        [speaker setVolume:volume];
        [speaker startSpeakingString:line];
    });
}

void clannad_macos_speech_stop(void)
{
    dispatch_async(dispatch_get_main_queue(), ^{
        if (clannad_speaker != nil)
            [clannad_speaker stopSpeaking];
    });
}

int clannad_macos_speech_speaking(void)
{
    if (clannad_speaker == nil)
        return 0;

    __block int speaking = 0;
    if ([NSThread isMainThread]) {
        speaking = [clannad_speaker isSpeaking] ? 1 : 0;
    } else {
        dispatch_sync(dispatch_get_main_queue(), ^{
            speaking = [clannad_speaker isSpeaking] ? 1 : 0;
        });
    }

    return speaking;
}
