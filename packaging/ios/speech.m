// Speech through the voice iOS already has.
//
// With VoiceOver on, an announcement goes through the reader itself
// (UIAccessibilityAnnouncementNotification), so it is spoken with the voice,
// rate and volume the player chose in the system, and the game's own
// synthesiser stays silent instead of talking over it. With VoiceOver off,
// AVSpeechSynthesizer ships with the system and speaks. Either way the game
// brings no speech engine of its own: the Rust side only needs four plain C
// calls, and the objects it touches live on the main queue, which is where the
// system expects them.

#import <AVFoundation/AVFoundation.h>
#import <UIKit/UIKit.h>

static AVSpeechSynthesizer *ClannadSynthesizer(void) {
    static AVSpeechSynthesizer *synthesizer;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        synthesizer = [[AVSpeechSynthesizer alloc] init];
    });
    return synthesizer;
}

// Runs a block on the main queue and waits for it. The speaker is called from
// the Rust speech thread, which is never the main queue.
static void OnMainSync(dispatch_block_t block) {
    if (NSThread.isMainThread) {
        block();
    } else {
        dispatch_sync(dispatch_get_main_queue(), block);
    }
}

// Says one line. `interrupt` asks for the line being spoken to stop first.
// `rate` and `volume` are both 0..1 with 0.5 neutral, the scale the Rust side
// normalizes to; AVSpeechUtterance uses the same one, so nothing is remapped.
// VoiceOver keeps its own queue and its own pacing, so there it is the reader
// that decides when this line follows the one before it.
void clannad_ios_speak(const char *text, int interrupt, float rate, float volume) {
    if (text == NULL) return;
    NSString *string = [NSString stringWithUTF8String:text];
    if (string.length == 0) return;
    float spoken_rate = MIN(MAX(rate, 0.0f), 1.0f);
    float spoken_volume = MIN(MAX(volume, 0.0f), 1.0f);
    OnMainSync(^{
        if (UIAccessibilityIsVoiceOverRunning()) {
            UIAccessibilityPostNotification(UIAccessibilityAnnouncementNotification, string);
            return;
        }
        AVSpeechSynthesizer *synthesizer = ClannadSynthesizer();
        if (interrupt) {
            [synthesizer stopSpeakingAtBoundary:AVSpeechBoundaryImmediate];
        }
        AVSpeechUtterance *utterance = [AVSpeechUtterance speechUtteranceWithString:string];
        utterance.rate = spoken_rate;
        utterance.volume = spoken_volume;
        [synthesizer speakUtterance:utterance];
    });
}

// Stops our own synthesiser. A VoiceOver announcement already posted cannot be
// taken back: the reader owns that queue.
void clannad_ios_stop(void) {
    OnMainSync(^{
        [ClannadSynthesizer() stopSpeakingAtBoundary:AVSpeechBoundaryImmediate];
    });
}

int clannad_ios_speaking(void) {
    __block int speaking = 0;
    OnMainSync(^{
        speaking = ClannadSynthesizer().isSpeaking ? 1 : 0;
    });
    return speaking;
}

// VoiceOver's name, or NULL while it is off. Asked again every time, so
// turning VoiceOver on or off mid-game is noticed.
const char *clannad_ios_reader(void) {
    __block BOOL running = NO;
    OnMainSync(^{
        running = UIAccessibilityIsVoiceOverRunning();
    });
    return running ? "VoiceOver" : NULL;
}
