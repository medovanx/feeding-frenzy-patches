// Addresses and helpers for FeedingFrenzy.exe (GameHouse build, 2005-07-18, no ASLR).
// Every address here was found in Ghidra; see docs/reverse-engineering.md.
#pragma once
#include <windows.h>
#include <cstdint>
#include <cstring>

namespace game {

// The game's std::string (MSVC 7.1 layout, 28 bytes).
struct Str {
    uint32_t alloc;
    union {
        char buf[16];
        char* ptr;
    };
    uint32_t size;
    uint32_t res;
    const char* c_str() const { return res < 16 ? buf : ptr; }
};
static_assert(sizeof(Str) == 28, "game std::string is 28 bytes");

// Game functions.
using StrAssignFn = void*(__thiscall*)(Str* self, const char* s, size_t n);   // 0x403b70
using FreeFn = void(__cdecl*)(void* p);                                       // 0x462dad
using AllocFn = void*(__cdecl*)(size_t n);                                    // 0x462421
using ScreenCtorFn = void*(__thiscall*)(void* self, int mostDerived);         // 0x44b530
using ShowScreenFn = void(__thiscall*)(void* app, void* screen, float fade);  // 0x42ba60
using HideScreenFn = void(__thiscall*)(void* app, void* screen, float fade);  // 0x42baf0
using SetListenerFn = void(__thiscall*)(void* screen, void* listener);        // 0x44aa80
using ActionFn = void(__thiscall*)(void* self, Str action);                   // 0x42f190
using PresentFn = void(__thiscall*)(void* display);                           // 0x474db0
using StartGameFn = void(__thiscall*)(void* app, int mode, int stage);        // 0x42ee90

inline StrAssignFn StrAssign = (StrAssignFn)0x403b70;
inline FreeFn Free = (FreeFn)0x462dad;
inline AllocFn Alloc = (AllocFn)0x462421;
inline ScreenCtorFn ScreenCtor = (ScreenCtorFn)0x44b530;
inline ShowScreenFn ShowScreen = (ShowScreenFn)0x42ba60;
inline HideScreenFn HideScreen = (HideScreenFn)0x42baf0;
inline SetListenerFn SetListener = (SetListenerFn)0x44aa80;
// Start a game (mode 0 normal, 1 time attack) at a stage (index in the stage manifest):
// resets the score keeper, sets the mode and loads the stage start screen.
inline StartGameFn StartGame = (StartGameFn)0x42ee90;

constexpr uintptr_t kAppPtr = 0x4c0880;          // the App object
constexpr uintptr_t kActionSlot = 0x4a663c;      // vtable slot: App::onAction(std::string)
constexpr uintptr_t kPresentSlot = 0x4ab978;     // vtable slot: DDrawDisplay::present()
constexpr uintptr_t kStageActionSlot = 0x4a5bc4; // vtable slot: StageScreen::onAction(std::string)
constexpr uint32_t kScreenSize = 0x154;          // size of a plain XML screen object
// The player fish (PlayerFish, vtable 0x4a2910, made by 0x417530 from its config):
constexpr uintptr_t kPlayerAnimPathSlot = 0x4a2910 + 0xe8;   // setAnimPath(std::string) 0x414af0: loads its art
constexpr int kSetFilterSlot = 0x1f0;            // setColorFilter(filter*) 0x4070a0, called before setAnimPath
// The colour filter an hsvOffset makes: 0x28 bytes, constructed with 0x448960(obj, 1);
// its first virtual function recolours one pixel: (x?, y?, r, g, b, a, &r, &g, &b, &a).
constexpr uint32_t kFilterSize = 0x28;
constexpr uintptr_t kFilterCtor = 0x448960;

// App fields.
constexpr int kAppState = 0x54;   // 4 = playing a stage
constexpr int kAppStage = 0x20;   // the stage manager while playing
constexpr int kAppScore = 0x58;   // the score keeper (see 0x4356a0): lives, score, two more ints, then the mode
constexpr int kKeeperInts = 5;    // what a saved race keeps of it: lives, score, +8, +0xc (6000 at start), +0x10
constexpr int kKeeperMode = 0x14;
constexpr int kAppStageIndex = 0x1e4;   // the stage being played, as an index in the stage manifest
// Stage manager fields.
constexpr int kStagePlayer = 0x128;
constexpr int kStageLayer = 0x124;      // the layer the fish swim in; its +0x2c/+0x30 is the scroll
constexpr int kStageName = 0x1ec;       // std::string: "Stage 1: Small Fish, Small Pond"
// Fish (and layer) fields.
constexpr int kPosX = 0x2c, kPosY = 0x30;
constexpr int kScaleX = 0x3c, kScaleY = 0x40;   // scaleX < 0: facing right
// Display fields.
constexpr int kBackSurface = 0x50;      // IDirectDrawSurface*

inline void* App() { return *(void**)kAppPtr; }

template <class T>
inline T Field(void* obj, int off) { return *(T*)((char*)obj + off); }

// Make a game string (allocated by the game, so the game may free it).
inline Str MakeStr(const char* s) {
    Str out{};
    out.res = 15;
    out.size = 0;
    out.buf[0] = 0;
    StrAssign(&out, s, strlen(s));
    return out;
}

inline void DestroyStr(Str& s) {
    if (s.res >= 16 && s.ptr) Free(s.ptr);
    s.res = 15;
    s.size = 0;
    s.buf[0] = 0;
}

// The current stage manager, or null when not playing.
inline void* Stage() {
    void* app = App();
    if (!app) return nullptr;
    int state = Field<int>(app, kAppState);
    if (state != 4 && state < 0xb) return nullptr;
    return Field<void*>(app, kAppStage);
}

inline void* Player() {
    void* st = Stage();
    return st ? Field<void*>(st, kStagePlayer) : nullptr;
}

inline int* Keeper() {
    void* app = App();
    return app ? Field<int*>(app, kAppScore) : nullptr;
}

inline int Score() {
    void* app = App();
    void* keeper = app ? Field<void*>(app, kAppScore) : nullptr;
    return keeper ? Field<int>(keeper, 4) : 0;
}

// Load an XML screen the way the game loads its own (see App::init at 0x42e509).
void* LoadScreen(const char* xmlPath);

}  // namespace game
