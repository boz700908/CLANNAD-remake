// C glue linked into the Switch build of clannad-remake.
//
// Adapted from MakrSas/horizon-switch (switch/nxshim/nxshim.c, MIT, see
// switch/LICENSE.horizon-switch): the libc functions Rust std calls on target_os = "horizon"
// that devkitA64 newlib / libnx lack, pthread keys past libnx's TLS slots, crash reports, and
// rename-over-existing. Added for this game: RomFS mount, audout output, controller polling.
#include <switch.h>
#include <errno.h>
#include <malloc.h>
#include <limits.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <unistd.h>

#define GAME_DIR "sdmc:/switch/clannad-remake"

ssize_t getrandom(void *buf, size_t len, unsigned int flags) {
    (void)flags;
    randomGet(buf, len);
    return (ssize_t)len;
}

long sysconf(int name) {
    switch (name) {
    case _SC_PAGESIZE: return 0x1000;
    case _SC_NPROCESSORS_CONF:
    case _SC_NPROCESSORS_ONLN: return 3; // applications run on cores 0-2
    case _SC_THREAD_STACK_MIN: return 0x4000;
    case _SC_GETPW_R_SIZE_MAX: return 1024;
    default: errno = EINVAL; return -1;
    }
}

// No dynamic loader on the Switch: code that probes for optional libraries gets a clean failure.
void *dlopen(const char *file, int mode) { (void)file; (void)mode; return 0; }
void *dlsym(void *handle, const char *name) { (void)handle; (void)name; return 0; }
int dlclose(void *handle) { (void)handle; return 0; }
char *dlerror(void) { return (char *)"the Switch has no dynamic loader"; }

// Crash traces (-Wl,--wrap=fatalThrow/diagAbortWithResult/abort): the result code and the
// return addresses (frame-pointer walk) go to GAME_DIR/fatal.txt before the system takes over.
static void write_trace(const char *what, unsigned result, void *anchor, void *ra) {
    mkdir(GAME_DIR, 0777);
    FILE *f = fopen(GAME_DIR "/fatal.txt", "w");
    if (!f) return;
    fprintf(f, "%s result 0x%x (%04u-%04u)\nanchor %p\nra %p\n", what, result,
            2000 + R_MODULE(result), R_DESCRIPTION(result), anchor, ra);
    uintptr_t *fp = (uintptr_t *)__builtin_frame_address(0);
    for (int i = 0; i < 48 && fp && ((uintptr_t)fp & 7) == 0; i++) {
        uintptr_t lr = fp[1];
        if (!lr) break;
        fprintf(f, "fp %p lr %p\n", (void *)fp, (void *)lr);
        fp = (uintptr_t *)fp[0];
    }
    fclose(f);
}

void __real_fatalThrow(Result err) NX_NORETURN;
void __wrap_fatalThrow(Result err) {
    write_trace("fatalThrow", err, (void *)&__wrap_fatalThrow, __builtin_return_address(0));
    __real_fatalThrow(err);
}

void __real_diagAbortWithResult(Result res) NX_NORETURN;
void __wrap_diagAbortWithResult(Result res) {
    write_trace("diagAbort", res, (void *)&__wrap_diagAbortWithResult, __builtin_return_address(0));
    __real_diagAbortWithResult(res);
}

// Rust's panic=abort ends here. Record the stack, then end the process without libnx's exit
// handlers (they close services other threads may still be using).
void __real_abort(void) NX_NORETURN;
void __wrap_abort(void) {
    write_trace("abort", 0, (void *)&__wrap_abort, __builtin_return_address(0));
    svcExitProcess();
    __real_abort();
}

// Rust's panic messages go to stderr: keep them in the game's folder.
__attribute__((constructor)) static void nxshim_keep_stderr(void) {
    mkdir(GAME_DIR, 0777);
    if (freopen(GAME_DIR "/stderr.txt", "w", stderr))
        setvbuf(stderr, NULL, _IONBF, 0);
}

// libnx calls this weak hook once its services are up, before constructors and main.
// A full NSP's RomFS holds the game data. The slim NSP (no RomFS section) and the NRO have
// none: romfsInit fails, which is fine, and the game reads sdmc:/switch/clannad-remake/data/.
static bool g_romfs;

void userAppInit(void) {
    g_romfs = R_SUCCEEDED(romfsInit());
}

void userAppExit(void) {
    if (g_romfs) romfsExit();
}

bool nxshim_romfs_mounted(void) { return g_romfs; }

// pthread keys (-Wl,--wrap=pthread_key_*, pthread_[gs]etspecific): libnx keeps keys in about 27
// TLS slots and Rust gives every thread_local! its own key. These keys live in a per-thread
// table held in one real libnx slot.
#define NX_KEYS 1024
int __real_pthread_key_create(pthread_key_t *key, void (*dtor)(void *));
void *__real_pthread_getspecific(pthread_key_t key);
int __real_pthread_setspecific(pthread_key_t key, const void *value);
static pthread_key_t nx_slot;
static pthread_once_t nx_once = PTHREAD_ONCE_INIT;
static void (*nx_dtors[NX_KEYS])(void *);
static unsigned char nx_used[NX_KEYS];
static unsigned nx_next;
static pthread_mutex_t nx_lock = PTHREAD_MUTEX_INITIALIZER;

static void nx_run_dtors(void *table) {
    void **t = table;
    __real_pthread_setspecific(nx_slot, t);
    for (int round = 0; round < 4; round++) {
        int again = 0;
        for (unsigned k = 0; k < NX_KEYS; k++) {
            void *v = t[k];
            if (v && nx_dtors[k]) {
                t[k] = 0;
                nx_dtors[k](v);
                again = 1;
            }
        }
        if (!again) break;
    }
    __real_pthread_setspecific(nx_slot, 0);
    free(t);
}

static void nx_init(void) { __real_pthread_key_create(&nx_slot, nx_run_dtors); }

static void **nx_table(int create) {
    pthread_once(&nx_once, nx_init);
    void **t = __real_pthread_getspecific(nx_slot);
    if (!t && create) {
        t = calloc(NX_KEYS, sizeof(void *));
        if (t) __real_pthread_setspecific(nx_slot, t);
    }
    return t;
}

int __wrap_pthread_key_create(pthread_key_t *key, void (*dtor)(void *)) {
    pthread_once(&nx_once, nx_init);
    pthread_mutex_lock(&nx_lock);
    unsigned k = nx_next;
    while (k < NX_KEYS && nx_used[k]) k++;
    if (k >= NX_KEYS) {
        for (k = 0; k < NX_KEYS && nx_used[k]; k++) {}
    }
    if (k >= NX_KEYS) {
        pthread_mutex_unlock(&nx_lock);
        return EAGAIN;
    }
    nx_used[k] = 1;
    nx_dtors[k] = dtor;
    nx_next = k + 1;
    pthread_mutex_unlock(&nx_lock);
    *key = (pthread_key_t)k;
    return 0;
}

int __wrap_pthread_key_delete(pthread_key_t key) {
    if ((unsigned)key >= NX_KEYS) return EINVAL;
    pthread_mutex_lock(&nx_lock);
    nx_used[key] = 0;
    nx_dtors[key] = 0;
    pthread_mutex_unlock(&nx_lock);
    return 0;
}

void *__wrap_pthread_getspecific(pthread_key_t key) {
    if ((unsigned)key >= NX_KEYS) return 0;
    void **t = nx_table(0);
    return t ? t[key] : 0;
}

int __wrap_pthread_setspecific(pthread_key_t key, const void *value) {
    if ((unsigned)key >= NX_KEYS) return EINVAL;
    void **t = nx_table(1);
    if (!t) return ENOMEM;
    t[key] = (void *)value;
    return 0;
}

// rename over an existing file (-Wl,--wrap=rename): POSIX replaces it, the Switch's file
// system refuses. Saves write a temporary file and rename it over the old one.
int __real_rename(const char *from, const char *to);
int __wrap_rename(const char *from, const char *to) {
    int rc = __real_rename(from, to);
    if (rc != 0 && (errno == EEXIST || errno == EACCES || errno == EPERM)) {
        struct stat st;
        if (stat(to, &st) != 0 || !S_ISREG(st.st_mode)) return rc;
        char backup[PATH_MAX];
        int length = snprintf(backup, sizeof(backup), "%s.cln-prev", to);
        if (length < 0 || (size_t)length >= sizeof(backup)) { errno = ENAMETOOLONG; return -1; }
        // A previous failed restore must survive until startup recovery.
        if (stat(backup, &st) == 0) { errno = EEXIST; return -1; }
        if (errno != ENOENT || __real_rename(to, backup) != 0) return -1;
        rc = __real_rename(from, to);
        if (rc == 0) {
            unlink(backup);
        } else {
            int failure = errno;
            __real_rename(backup, to);
            errno = failure;
        }
    }
    return rc;
}

// The cores this process may use (its kernel core mask), for std's available_parallelism.
size_t nxshim_cpu_count(void) {
    u64 mask = 0;
    if (R_FAILED(svcGetInfo(&mask, InfoType_CoreMask, CUR_PROCESS_HANDLE, 0)))
        return 3;
    return (size_t)__builtin_popcountll(mask & 0xF);
}

// ---- Start-up speed ------------------------------------------------------------------------
// Loading parses ~150 MB of JSON and reads ~85 MB of fonts. Official games raise the CPU from
// 1020 MHz to 1785 MHz while loading (FastLoad); it also drops the GPU to its lowest clock, so
// src/main.rs turns it off again before the first frame. Applications only (7.0.0+); the .nro
// in applet mode gets false and runs at the normal clock.
bool nxshim_cpu_boost(bool on) {
    AppletType type = appletGetAppletType();
    if (type != AppletType_Application && type != AppletType_SystemApplication) return false;
    return R_SUCCEEDED(appletSetCpuBoostMode(on ? ApmCpuBoostMode_FastLoad : ApmCpuBoostMode_Normal));
}

// libnx starts every new thread on the process's default core (0), so start-up workers ask for
// a core of their own (the npdm allows 0-2).
bool nxshim_pin_thread(int core) {
    if (core < 0 || core > 2) return false;
    return R_SUCCEEDED(svcSetThreadCoreMask(CUR_THREAD_HANDLE, core, 1u << core));
}

// A full application has ~3 GB; the .nro in applet mode has far less, so it loads one file at a
// time.
bool nxshim_full_memory(void) {
    AppletType type = appletGetAppletType();
    return type == AppletType_Application || type == AppletType_SystemApplication;
}

bool nxshim_is_docked(void) {
    return appletGetOperationMode() == AppletOperationMode_Console;
}

// ---- Controllers -------------------------------------------------------------------------
// Player 1 in any standard style: handheld, a detached Joy-Con pair, a Pro Controller, or one
// Joy-Con held sideways (src/gamepad.rs rotates its buttons).
static PadState g_pad;
static bool g_pad_ready;

void nxshim_pad_init(void) {
    if (g_pad_ready) return;
    hidInitialize(); // reference counted; winit's event loop opens it too
    padConfigureInput(1, HidNpadStyleSet_NpadStandard);
    padInitializeDefault(&g_pad);
    hidSetNpadJoyHoldType(HidNpadJoyHoldType_Horizontal);
    g_pad_ready = true;
}

u64 nxshim_pad_buttons(void) {
    if (!g_pad_ready) return 0;
    padUpdate(&g_pad);
    return padGetButtons(&g_pad);
}

// One read per frame: buttons, the style set, and both sticks (-32767..32767, +y up).
void nxshim_pad_read(u64 *buttons, u32 *style, s32 sticks[4]) {
    *buttons = 0;
    *style = 0;
    sticks[0] = sticks[1] = sticks[2] = sticks[3] = 0;
    if (!g_pad_ready) return;
    padUpdate(&g_pad);
    *buttons = padGetButtons(&g_pad);
    *style = padGetStyleSet(&g_pad);
    HidAnalogStickState l = padGetStickPos(&g_pad, 0), r = padGetStickPos(&g_pad, 1);
    sticks[0] = l.x;
    sticks[1] = l.y;
    sticks[2] = r.x;
    sticks[3] = r.y;
}

// A lone Joy-Con as its own controller (single assignment) or the usual pair.
void nxshim_pad_single(bool single) {
    if (single)
        hidSetNpadJoyAssignmentModeSingleByDefault(HidNpadIdType_No1);
    else
        hidSetNpadJoyAssignmentModeDual(HidNpadIdType_No1);
}

// HD Rumble: a short pulse on the handheld pair or player 1's controller.
static HidVibrationDeviceHandle g_vib[2][2];
static bool g_vib_ready;

static void vib_init(void) {
    if (g_vib_ready) return;
    if (R_SUCCEEDED(hidInitializeVibrationDevices(g_vib[0], 2, HidNpadIdType_Handheld,
                                                  HidNpadStyleTag_NpadHandheld)) &&
        R_SUCCEEDED(hidInitializeVibrationDevices(g_vib[1], 2, HidNpadIdType_No1,
                                                  HidNpadStyleTag_NpadJoyDual)))
        g_vib_ready = true;
}

void nxshim_rumble(float amplitude) {
    vib_init();
    if (!g_vib_ready) return;
    HidVibrationValue v[2];
    for (int i = 0; i < 2; i++) {
        v[i].amp_low = amplitude;
        v[i].freq_low = 160.0f;
        v[i].amp_high = amplitude;
        v[i].freq_high = 320.0f;
    }
    hidSendVibrationValues(g_vib[0], v, 2);
    hidSendVibrationValues(g_vib[1], v, 2);
}

// ---- System font ---------------------------------------------------------------------------
// The NintendoExt shared font (button symbols at U+E0E0...), already decrypted by pl.
bool nxshim_nintendo_ext_font(const void **data, size_t *size) {
    static bool ready;
    if (!ready) {
        if (R_FAILED(plInitialize(PlServiceType_User))) return false;
        ready = true;
    }
    PlFontData font;
    if (R_FAILED(plGetSharedFontByType(&font, PlSharedFontType_NintendoExt))) return false;
    *data = font.address;
    *size = font.size;
    return true;
}

// Any shared font (PlSharedFontType_*), for the start-up message screen.
bool nxshim_shared_font(int type, const void **data, size_t *size) {
    const void *ext;
    size_t ext_size;
    if (!nxshim_nintendo_ext_font(&ext, &ext_size)) return false; // initializes pl
    PlFontData font;
    if (R_FAILED(plGetSharedFontByType(&font, (PlSharedFontType)type))) return false;
    *data = font.address;
    *size = font.size;
    return true;
}

// ---- Start-up message screen ---------------------------------------------------------------
// Before winit / EGL take the window: a plain linear framebuffer the Rust side fills with
// rendered text (missing or mismatched game data), closed again before the game starts.
static Framebuffer g_fb;
static bool g_fb_open;

bool nxshim_fb_open(u32 width, u32 height) {
    if (g_fb_open) return true;
    if (R_FAILED(framebufferCreate(&g_fb, nwindowGetDefault(), width, height, PIXEL_FORMAT_RGBA_8888, 2)))
        return false;
    if (R_FAILED(framebufferMakeLinear(&g_fb))) {
        framebufferClose(&g_fb);
        return false;
    }
    g_fb_open = true;
    return true;
}

// pixels: width*height RGBA8 rows.
void nxshim_fb_present(const u32 *pixels, u32 width, u32 height) {
    if (!g_fb_open) return;
    u32 stride;
    u8 *dst = framebufferBegin(&g_fb, &stride);
    for (u32 y = 0; y < height; y++) memcpy(dst + (size_t)y * stride, pixels + (size_t)y * width, width * 4);
    framebufferEnd(&g_fb);
}

void nxshim_fb_close(void) {
    if (g_fb_open) framebufferClose(&g_fb);
    g_fb_open = false;
}

// False once the system asks the program to close (HOME menu "close", power off).
bool nxshim_main_loop(void) { return appletMainLoop(); }

// The patched winit has no IME on Horizon. Run the keyboard from the UI thread.
int nxshim_timeline_keyboard(const char *initial, char *output, size_t capacity) {
    SwkbdConfig keyboard;
    if (R_FAILED(swkbdCreate(&keyboard, 0))) return -1;
    swkbdConfigMakePresetDefault(&keyboard);
    swkbdConfigSetStringLenMax(&keyboard, 80);
    swkbdConfigSetStringLenMin(&keyboard, 0);
    swkbdConfigSetInitialText(&keyboard, initial);
    Result result = swkbdShow(&keyboard, output, capacity);
    swkbdClose(&keyboard);
    return R_SUCCEEDED(result) ? 1 : 0;
}

// Fallback when no shared font is available: libnx's text console (ASCII only).
void nxshim_console_message(const char *ascii) {
    consoleInit(NULL);
    printf("%s\n\nPress + to exit.\n", ascii);
    consoleUpdate(NULL);
    nxshim_pad_init();
    while (appletMainLoop()) {
        if (nxshim_pad_buttons() & HidNpadButton_Plus) break;
        consoleUpdate(NULL);
        svcSleepThread(16000000);
    }
    consoleExit(NULL);
}

// ---- Applet events -------------------------------------------------------------------------
// Hooks run inside appletMainLoop (winit's loop); the game takes the accumulated flags each
// frame. HOME / sleep notify the game before it is suspended.
#define NX_EV_FOCUS_LOST 1u
#define NX_EV_FOCUS_GAINED 2u
#define NX_EV_RESUMED 4u
#define NX_EV_MODE 8u
#define NX_EV_EXIT 16u
static volatile u32 g_events;
static AppletHookCookie g_hook;

static void applet_hook(AppletHookType hook, void *param) {
    (void)param;
    switch (hook) {
    case AppletHookType_OnFocusState:
        g_events |= appletGetFocusState() == AppletFocusState_InFocus ? NX_EV_FOCUS_GAINED
                                                                      : NX_EV_FOCUS_LOST;
        break;
    case AppletHookType_OnResume: g_events |= NX_EV_RESUMED; break;
    case AppletHookType_OnOperationMode: g_events |= NX_EV_MODE; break;
    case AppletHookType_OnExitRequest: g_events |= NX_EV_EXIT; break;
    default: break;
    }
}

void nxshim_events_init(void) {
    static bool ready;
    if (ready) return;
    ready = true;
    appletSetFocusHandlingMode(AppletFocusHandlingMode_SuspendHomeSleepNotify);
    appletHook(&g_hook, applet_hook, NULL);
}

u32 nxshim_take_events(void) {
    u32 events = __atomic_exchange_n(&g_events, 0, __ATOMIC_SEQ_CST);
    return events;
}

// The default window's buffer size (call before the EGL surface exists).
bool nxshim_set_window_size(u32 width, u32 height) {
    return R_SUCCEEDED(nwindowSetDimensions(nwindowGetDefault(), width, height));
}

// ---- Wall clock ------------------------------------------------------------------------------
// The account-save filesystem reports no file timestamps, so a save cannot be dated from
// its mtime and has to carry the time it was written. Report failure rather than returning
// zero: newlib turns a failed time read into EIO, which would make Rust's SystemTime::now()
// panic instead of quietly yielding 1970.
bool nxshim_time_now(u64 *out) {
    if (!out) return false;
    u64 now = 0;
    if (R_FAILED(timeGetCurrentTime(TimeType_Default, &now))) return false;
    *out = now;
    return true;
}

// ---- Save data -----------------------------------------------------------------------------
// As an installed title (NSO), saves live in the console's save data for the user picked at
// launch (NACP startup_user_account = Required), mounted as "save:". Pattern from Otorhin's
// Renpy2Switch (switch/source/main.c). An .nro keeps using the SD card.
static u64 g_progid;
static AccountUid g_uid;
static bool g_save_mounted;
static u64 g_save_owner;

static u64 nacp_save_owner(void) {
    if (g_save_owner) return g_save_owner;
    g_save_owner = g_progid;
    if (R_SUCCEEDED(nsInitialize())) {
        NsApplicationControlData *data = malloc(sizeof(NsApplicationControlData));
        u64 size = 0;
        if (data && R_SUCCEEDED(nsGetApplicationControlData(NsApplicationControlSource_Storage,
                                                             g_progid, data, sizeof(*data),
                                                             &size)) &&
            data->nacp.save_data_owner_id)
            g_save_owner = data->nacp.save_data_owner_id;
        free(data);
        nsExit();
    }
    return g_save_owner;
}

static Result create_save(s64 size, s64 journal) {
    FsSaveDataAttribute attr;
    memset(&attr, 0, sizeof(attr));
    attr.application_id = g_progid;
    attr.uid = g_uid;
    attr.save_data_type = FsSaveDataType_Account;
    FsSaveDataCreationInfo info;
    memset(&info, 0, sizeof(info));
    info.save_data_size = size;
    info.journal_size = journal;
    info.available_size = 0x8000;
    info.owner_id = nacp_save_owner();
    info.save_data_space_id = FsSaveDataSpaceId_User;
    FsSaveDataMetaInfo meta;
    memset(&meta, 0, sizeof(meta));
    return fsCreateSaveDataFileSystem(&attr, &info, &meta);
}

// 1: mounted "save:"; 0: not an installed title (use the SD card); <0: failed (result in *rc).
int nxshim_save_mount(s64 size, s64 journal, u32 *rc_out) {
    *rc_out = 0;
    if (!envIsNso()) return 0;
    Result rc = svcGetInfo(&g_progid, InfoType_ProgramId, CUR_PROCESS_HANDLE, 0);
    if (R_SUCCEEDED(rc)) rc = accountInitialize(AccountServiceType_Application);
    if (R_SUCCEEDED(rc) && R_FAILED(accountGetPreselectedUser(&g_uid))) {
        s32 count = 0;
        accountGetUserCount(&count);
        if (count == 1) {
            s32 loaded = 0;
            accountListAllUsers(&g_uid, 1, &loaded);
        } else {
            PselUserSelectionSettings settings;
            memset(&settings, 0, sizeof(settings));
            rc = pselShowUserSelector(&g_uid, &settings);
        }
    }
    if (R_SUCCEEDED(rc) && !accountUidIsValid(&g_uid)) rc = MAKERESULT(Module_Libnx, LibnxError_NotFound);
    if (R_SUCCEEDED(rc)) {
        rc = fsdevMountSaveData("save", g_progid, g_uid);
        if (R_FAILED(rc) && R_SUCCEEDED(create_save(size, journal)))
            rc = fsdevMountSaveData("save", g_progid, g_uid);
    }
    *rc_out = rc;
    if (R_FAILED(rc)) return -1;
    g_save_mounted = true;
    return 1;
}

// Flushes "save:" to the console's storage; nothing is kept until this runs.
u32 nxshim_save_commit(void) {
    if (!g_save_mounted) return MAKERESULT(Module_Libnx, LibnxError_NotFound);
    return fsdevCommitDevice("save");
}

// Free bytes in "save:" (or -1).
s64 nxshim_save_free(void) {
    if (!g_save_mounted) return -1;
    FsFileSystem *fs = fsdevGetDeviceFileSystem("save");
    s64 free_size = 0;
    if (!fs || R_FAILED(fsFsGetFreeSpace(fs, "/", &free_size))) return -1;
    return free_size;
}

// Grows the save data by `grow` bytes: commit, unmount, extend, remount.
u32 nxshim_save_extend(s64 grow, s64 journal) {
    if (!g_save_mounted) return 0;
    FsFileSystem *fs = fsdevGetDeviceFileSystem("save");
    s64 total = 0;
    if (fs) fsFsGetTotalSpace(fs, "/", &total);
    Result committed = fsdevCommitDevice("save");
    if (R_FAILED(committed)) return committed;
    fsdevUnmountDevice("save");
    g_save_mounted = false;
    Result rc = MAKERESULT(Module_Libnx, LibnxError_NotFound);
    FsSaveDataInfoReader reader;
    if (R_SUCCEEDED(fsOpenSaveDataInfoReader(&reader, FsSaveDataSpaceId_User))) {
        FsSaveDataInfo info;
        s64 entries = 0;
        while (R_SUCCEEDED(fsSaveDataInfoReaderRead(&reader, &info, 1, &entries)) && entries) {
            if (info.save_data_type == FsSaveDataType_Account &&
                info.application_id == g_progid && info.uid.uid[0] == g_uid.uid[0] &&
                info.uid.uid[1] == g_uid.uid[1]) {
                rc = fsExtendSaveDataFileSystem(info.save_data_space_id, info.save_data_id,
                                                total + grow, journal);
                break;
            }
        }
        fsSaveDataInfoReaderClose(&reader);
    }
    Result mount_rc = fsdevMountSaveData("save", g_progid, g_uid);
    if (R_FAILED(mount_rc)) return mount_rc;
    g_save_mounted = true;
    return rc;
}

void nxshim_save_unmount(void) {
    if (!g_save_mounted) return;
    fsdevCommitDevice("save");
    fsdevUnmountDevice("save");
    g_save_mounted = false;
}

// ---- Audio (audout) ----------------------------------------------------------------------
// 48 kHz stereo signed 16-bit, the format audout plays natively. Three buffers rotate: the
// game's audio thread fills whichever the service has finished with.
#define AUD_BUFFERS 3
static AudioOutBuffer g_aud_buf[AUD_BUFFERS];
static void *g_aud_mem[AUD_BUFFERS];
static size_t g_aud_size;
static bool g_aud_open;

u32 nxshim_audio_open(u32 frames_per_buffer) {
    if (g_aud_open) return audoutGetSampleRate();
    if (R_FAILED(audoutInitialize())) return 0;
    if (R_FAILED(audoutStartAudioOut())) {
        audoutExit();
        return 0;
    }
    size_t bytes = (size_t)frames_per_buffer * 2 * sizeof(s16);
    g_aud_size = (bytes + 0xFFF) & ~(size_t)0xFFF;
    for (int i = 0; i < AUD_BUFFERS; i++) {
        g_aud_mem[i] = memalign(0x1000, g_aud_size);
        if (!g_aud_mem[i]) return 0;
        memset(g_aud_mem[i], 0, g_aud_size);
        armDCacheFlush(g_aud_mem[i], g_aud_size);
        g_aud_buf[i].next = NULL;
        g_aud_buf[i].buffer = g_aud_mem[i];
        g_aud_buf[i].buffer_size = g_aud_size;
        g_aud_buf[i].data_size = bytes;
        g_aud_buf[i].data_offset = 0;
        audoutAppendAudioOutBuffer(&g_aud_buf[i]);
    }
    g_aud_open = true;
    return audoutGetSampleRate();
}

int nxshim_audio_write(const s16 *samples, u32 frames) {
    if (!g_aud_open) return -1;
    AudioOutBuffer *released = NULL;
    u32 count = 0;
    Result rc = audoutWaitPlayFinish(&released, &count, 50000000ULL);
    if (R_VALUE(rc) == KERNELRESULT(TimedOut)) return 1;
    if (R_FAILED(rc)) return -1;
    if (!released || count == 0) return 1;
    size_t bytes = (size_t)frames * 2 * sizeof(s16);
    if (bytes > g_aud_size) bytes = g_aud_size;
    memcpy(released->buffer, samples, bytes);
    released->data_size = bytes;
    released->data_offset = 0;
    armDCacheFlush(released->buffer, bytes);
    return R_SUCCEEDED(audoutAppendAudioOutBuffer(released)) ? 0 : -1;
}

void nxshim_audio_close(void) {
    if (!g_aud_open) return;
    audoutStopAudioOut();
    audoutExit();
    for (int i = 0; i < AUD_BUFFERS; i++) {
        free(g_aud_mem[i]);
        g_aud_mem[i] = NULL;
    }
    g_aud_open = false;
}


int nxshim_text_input(const char *title,const char *prompt,const char *initial,const char *confirm,u32 limit,bool numeric,char *output,size_t capacity) {
    SwkbdConfig keyboard; if(R_FAILED(swkbdCreate(&keyboard,0)))return -1;
    swkbdConfigMakePresetDefault(&keyboard); swkbdConfigSetType(&keyboard,numeric?SwkbdType_NumPad:SwkbdType_Normal);
    swkbdConfigSetHeaderText(&keyboard,title); swkbdConfigSetSubText(&keyboard,prompt); swkbdConfigSetGuideText(&keyboard,prompt);
    swkbdConfigSetOkButtonText(&keyboard,confirm); swkbdConfigSetStringLenMax(&keyboard,limit); swkbdConfigSetStringLenMin(&keyboard,0);
    swkbdConfigSetInitialText(&keyboard,initial); Result result=swkbdShow(&keyboard,output,capacity); swkbdClose(&keyboard);
    return R_SUCCEEDED(result)?1:0;
}

