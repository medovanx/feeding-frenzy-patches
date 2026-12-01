// ffmod.dll: online play for Feeding Frenzy.
//
// FeedingFrenzy.exe (patched by tools/patch.py) loads this DLL before it starts. The DLL
// hooks three virtual functions by replacing their vtable slots:
//   App::onAction(std::string)  - menu buttons; adds the "online*" actions (rooms, lobby)
//                                 and starts everyone in a room together
//   StageScreen::onAction       - Continue on a stage start screen starts everyone waiting there
//   DDrawDisplay::present()     - every frame; runs the room and draws the other players'
//                                 fish and the standings over the picture just before it is shown
#include <windows.h>

#include <algorithm>
#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <map>
#include <string>
#include <vector>
#include <share.h>

#include "archive.h"
#include "game.h"
#include "log.h"
#include "net.h"

#pragma comment(lib, "msimg32.lib")

namespace {

std::wstring g_dir;          // the game folder
FILE* g_log = nullptr;
std::string g_name = "Player";
std::string g_hostAddress;   // from ffmod.ini; empty = find on the LAN
std::string g_auto;          // FFMOD_AUTO=host|join: drive the menus by itself (for tests)

game::ActionFn g_origAction = nullptr;
game::ActionFn g_origStageAction = nullptr;   // the stage screens' buttons (Continue, Next Stage...)
game::PresentFn g_origPresent = nullptr;
bool g_runningRemote = false;   // an action the other side asked for is being run
DWORD g_firstFrame = 0;
DWORD g_lastSend = 0;
std::string g_toast;
DWORD g_toastUntil = 0;

// Menu actions the host's game sends to everyone else's (they wait for them).
const char* const kSharedActions[] = {"newGame", "timeGame"};
bool g_playing = false;   // the local stage is running (the fish has moved)

std::string CurrentStageName() {
    void* st = game::Stage();
    return st ? std::string(((game::Str*)((char*)st + game::kStageName))->c_str()) : std::string();
}

bool IsShared(const std::string& a) {
    for (auto* s : kSharedActions)
        if (a == s) return true;
    return false;
}

void Toast(const std::string& s, DWORD ms = 3000) {
    g_toast = s;
    g_toastUntil = GetTickCount() + ms;
}

void RunAction(const std::string& action);

// ---- saved race -------------------------------------------------------------------

// Each player's game keeps where they got to in their last online race (ffmod.ini,
// [race]): the stage and the score keeper as that stage began. The host's Saved Race
// starts everyone at the host's saved stage, each with their own saved score and lives.
std::string g_ini;   // ffmod.ini, ANSI path

struct SavedRace {
    bool ok = false;
    int mode = 0, stage = 0;
    int keeper[game::kKeeperInts] = {};
    std::string stageName;
};
SavedRace g_save;

SavedRace LoadSave() {
    SavedRace s;
    char v[128];
    auto num = [&](const char* key, int def) { return (int)GetPrivateProfileIntA("race", key, def, g_ini.c_str()); };
    s.stage = num("stage", -1);
    s.mode = num("mode", 0);
    const char* keys[game::kKeeperInts] = {"lives", "score", "keeper2", "keeper3", "keeper4"};
    for (int i = 0; i < game::kKeeperInts; i++) s.keeper[i] = num(keys[i], 0);
    GetPrivateProfileStringA("race", "stageName", "", v, sizeof v, g_ini.c_str());
    s.stageName = v;
    s.ok = s.stage >= 0 && (s.mode == 0 || s.mode == 1) && s.keeper[0] > 0;
    return s;
}

void WriteSave(const SavedRace& s) {
    auto put = [&](const char* key, int v) { WritePrivateProfileStringA("race", key, std::to_string(v).c_str(), g_ini.c_str()); };
    put("stage", s.stage);
    put("mode", s.mode);
    const char* keys[game::kKeeperInts] = {"lives", "score", "keeper2", "keeper3", "keeper4"};
    for (int i = 0; i < game::kKeeperInts; i++) put(keys[i], s.keeper[i]);
    WritePrivateProfileStringA("race", "stageName", s.stageName.c_str(), g_ini.c_str());
    g_save = s;
    g_save.ok = true;
}

// ---- online screens -----------------------------------------------------------------

// The pop-ups, made by tools/online.py. Only one is shown at a time.
enum Screen { kNoScreen, kOnline, kRooms, kLobbyHost, kLobbyHostSaved, kLobbyGuest, kLobbyReady, kScreenCount };
const char* const kScreenFiles[kScreenCount] = {
    nullptr, "config\\onlineScreen.xml", "config\\onlineRooms.xml", "config\\onlineLobbyHost.xml",
    "config\\onlineLobbyHostSaved.xml", "config\\onlineLobbyGuest.xml", "config\\onlineLobbyReady.xml"};
bool IsHostLobby(int s) { return s == kLobbyHost || s == kLobbyHostSaved; }
void* g_screens[kScreenCount] = {};
Screen g_shown = kNoScreen;
std::vector<net::Room> g_roomsShown;   // the rows on the rooms screen, as last drawn
bool g_ready = false;

// Pop-up geometry, as in tools/online.py (the pop-up sits at 92 + 107, 50).
constexpr int kPopX = 199, kPopY = 50, kPopW = 457;
constexpr int kRowX = 38, kRowY = 78, kRowW = 380, kRowStep = 44, kRows = 5;

void HideScreen() {
    if (g_shown != kNoScreen && g_screens[g_shown]) game::HideScreen(game::App(), g_screens[g_shown], 0.1f);
    g_shown = kNoScreen;
}

void ShowScreen(Screen s) {
    if (g_shown == s) return;
    if (!g_screens[s]) g_screens[s] = game::LoadScreen(kScreenFiles[s]);
    if (!g_screens[s]) {
        LOG("could not load %s", kScreenFiles[s]);
        return;
    }
    HideScreen();
    game::ShowScreen(game::App(), g_screens[s], 0.2f);
    g_shown = s;
    LOG("screen: %s", kScreenFiles[s]);
}

void ShowOnlineHome() {
    switch (net::GetRole()) {
    case net::Role::Host: ShowScreen(g_save.ok ? kLobbyHostSaved : kLobbyHost); break;
    case net::Role::Guest: ShowScreen(g_ready ? kLobbyReady : kLobbyGuest); break;
    case net::Role::Browsing: ShowScreen(kRooms); break;
    default: ShowScreen(kOnline);
    }
}

// Returns true when the action was handled here and must not reach the game.
bool OnAction(const std::string& a) {
    if (a == "online") {
        ShowOnlineHome();
        return true;
    }
    if (a == "onlineHost") {
        net::HostStart(g_name);
        ShowOnlineHome();
        return true;
    }
    if (a == "onlineJoin") {
        net::BrowseStart(g_name, g_hostAddress);
        g_roomsShown.clear();
        ShowScreen(kRooms);
        return true;
    }
    if (a.rfind("onlineRoom", 0) == 0) {
        size_t i = (size_t)atoi(a.c_str() + 10);
        if (i < g_roomsShown.size()) {
            LOG("joining %s at %s", g_roomsShown[i].name.c_str(), g_roomsShown[i].address.c_str());
            g_ready = false;
            net::JoinRoom(g_roomsShown[i]);
            ShowScreen(kLobbyGuest);
        }
        return true;
    }
    if (a == "onlineReady") {
        net::SetReady();
        g_ready = true;
        ShowScreen(kLobbyReady);
        return true;
    }
    if (a == "onlineGoNew" || a == "onlineGoTime") {
        HideScreen();
        RunAction(a == "onlineGoNew" ? "newGame" : "timeGame");
        return true;
    }
    if (a == "onlineGoSaved") {
        if (g_save.ok) RunAction("resume|" + std::to_string(g_save.mode) + "|" + std::to_string(g_save.stage));
        return true;
    }
    if (a == "onlineLeave") {
        net::Stop();
        g_ready = false;
        ShowScreen(kOnline);
        return true;
    }
    if (a == "onlineBack") {
        HideScreen();
        return true;
    }
    if (net::Connected() && IsShared(a) && !g_runningRemote) {
        if (net::GetRole() == net::Role::Guest) {
            Toast(net::HostName() + " (the host) starts the race");
            return true;
        }
        net::SetRacing(true);
        net::SendAction(a);
    }
    if (IsShared(a)) HideScreen();
    return false;
}

void __fastcall ActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("action: %s%s", a.c_str(), g_runningRemote ? " (from another player)" : "");
    if (OnAction(a)) {
        game::DestroyStr(action);
        return;
    }
    g_origAction(self, action);   // the game frees the string
}

// The stage screens (stage start, stage complete, game over) report their buttons to
// their own listener, StageScreen::onAction (0x429c50). It only uses the stage manager
// it was made for (at +0x14), so another player's click can be run with a stand-in.
bool IsStageAction(const std::string& a) { return a == "stageStart" || a == "nextStage"; }

// Continue on a stage start screen: whoever clicks first starts their own stage, and
// starts everyone's who is waiting on the same stage's start screen. Nothing else on the
// stage screens is shared, so no game is ever pulled out of a stage it is playing.
void __fastcall StageActionHook(void* self, void* /*edx*/, game::Str action) {
    std::string a = action.c_str();
    LOG("stage action: %s%s", a.c_str(), g_runningRemote ? " (from another player)" : "");
    if (net::Connected() && a == "stageStart" && !g_runningRemote) net::SendAction("stageStart|" + CurrentStageName());
    g_origStageAction(self, action);
}

void RunStageAction(const std::string& action) {
    void* stageMgr = game::Field<void*>(game::App(), game::kAppStage);
    if (!stageMgr) return;
    alignas(8) char standIn[0x40] = {};
    *(void**)(standIn + 0x14) = stageMgr;
    StageActionHook(standIn, nullptr, game::MakeStr(action.c_str()));
}

// The host's Saved Race: everyone starts the host's saved stage, with their own saved
// score and lives when they have a saved race in the same mode (a fresh start otherwise).
void Resume(int mode, int stage) {
    if (net::GetRole() == net::Role::Host && !g_runningRemote) {
        net::SetRacing(true);
        net::SendAction("resume|" + std::to_string(mode) + "|" + std::to_string(stage));
    }
    if (g_runningRemote && g_playing) {
        LOG("not resuming: a stage is being played here");
        return;
    }
    HideScreen();
    game::StartGame(game::App(), mode, stage);
    int* k = game::Keeper();
    if (k && g_save.ok && g_save.mode == mode) memcpy(k, g_save.keeper, sizeof g_save.keeper);
    LOG("resumed race: mode %d, stage %d, score %d, lives %d", mode, stage, k ? k[1] : 0, k ? k[0] : 0);
}

// A Continue from another player that arrived while this game was still loading.
std::string g_followStage;
DWORD g_followSince = 0;

void FollowLate() {
    if (g_followStage.empty()) return;
    static DWORD seen = 0;
    DWORD now = GetTickCount();
    if (g_playing || now - g_followSince > 30000) {
        g_followStage.clear();
        return;
    }
    if (CurrentStageName() != g_followStage) {
        seen = 0;
        return;
    }
    if (!seen) seen = now;
    if (now - seen < 700) return;   // let the start screen finish appearing
    LOG("following into %s after loading", g_followStage.c_str());
    g_followStage.clear();
    seen = 0;
    g_runningRemote = true;
    RunStageAction("stageStart");
    g_runningRemote = false;
}

void RunAction(const std::string& action) {
    if (action.rfind("resume|", 0) == 0) {
        int mode = 0, stage = 0;
        if (sscanf_s(action.c_str() + 7, "%d|%d", &mode, &stage) == 2 && (mode == 0 || mode == 1) && stage >= 0 && stage < 100)
            Resume(mode, stage);
        return;
    }
    if (action.rfind("stageStart|", 0) == 0) {
        // Another player continued into a stage: follow only from that stage's start screen.
        std::string stage = action.substr(11);
        if (!g_playing && CurrentStageName() == stage) RunStageAction("stageStart");
        else if (!g_playing && CurrentStageName().empty()) {
            // Still loading (a slow PC): follow once this stage's start screen is up.
            g_followStage = stage;
            g_followSince = GetTickCount();
            LOG("will follow into %s once it has loaded", stage.c_str());
        } else LOG("not following into %s (here: %s, %s)", stage.c_str(), CurrentStageName().c_str(), g_playing ? "playing" : "not playing");
        return;
    }
    if (IsStageAction(action)) {
        RunStageAction(action);
        return;
    }
    ActionHook((char*)game::App() + 0xc, nullptr, game::MakeStr(action.c_str()));
}

// ---- drawing ----------------------------------------------------------------------

std::string FormatScore(int v) {
    std::string s = std::to_string(v < 0 ? -v : v);
    for (int i = (int)s.size() - 3; i > 0; i -= 3) s.insert(i, ",");
    return v < 0 ? "-" + s : s;
}

// Text in one of the game's own fonts. align: 0 left, 1 centre, 2 right.
constexpr const char* kInfoFont = "resources/menus/infoText14.xml";
constexpr const char* kHudFont = "resources/hud/textFont.xml";
constexpr COLORREF kGold = RGB(255, 236, 140), kWhite = RGB(255, 255, 255), kGreen = RGB(190, 255, 190);

void DrawGameText(HDC dc, const char* font, int x, int y, const std::string& s, COLORREF tint, int align, BYTE alpha = 255) {
    const sprites::Font* f = sprites::LoadFont(font);
    if (!f) return;
    int w = sprites::TextWidth(f, s);
    if (align == 1) x -= w / 2;
    if (align == 2) x -= w;
    sprites::DrawString(dc, f, x, y, s, tint, alpha);
}

// How one other player's fish is being drawn: where it was last drawn, and when it last
// turned or ate (to play those animations).
struct Ghost {
    float lastSx = 0;
    int lastScore = 0;
    DWORD turnAt = 0, eatAt = 0;
    float dx = 0, dy = 0;
    bool placed = false, logged = false;
    DWORD lastLog = 0;
};
std::map<int, Ghost> g_ghosts;

void DrawGhost(HDC dc, const net::RemoteFish& rf) {
    const net::FishState& r = rf.state;
    void* stage = game::Stage();
    if (!stage) return;
    std::string species = archive::SpeciesForStage(r.stage);
    const auto* swim = sprites::Anim(species, "swim");
    const auto* turn = sprites::Anim(species, "turn");
    const auto* eat = sprites::Anim(species, "eat");
    if (!swim || swim->empty()) return;
    void* layer = game::Field<void*>(stage, game::kStageLayer);
    float ox = layer ? game::Field<float>(layer, game::kPosX) : 0.f;
    float oy = layer ? game::Field<float>(layer, game::kPosY) : 0.f;

    // Play the game's turn animation when the fish changes direction, and its eat
    // animation when that player's score goes up; swim otherwise.
    Ghost& g = g_ghosts[rf.id];
    DWORD now = GetTickCount();
    if (g.lastSx != 0 && (g.lastSx < 0) != (r.sx < 0)) g.turnAt = now;
    if (r.score > g.lastScore && g.placed) g.eatAt = now;
    g.lastSx = r.sx;
    g.lastScore = r.score;
    const std::vector<sprites::Frame>* set = swim;
    DWORD started = 0;
    if (eat && !eat->empty() && now - g.eatAt < eat->size() * 33) {
        set = eat;
        started = g.eatAt;
    } else if (turn && !turn->empty() && now - g.turnAt < turn->size() * 33) {
        set = turn;
        started = g.turnAt;
    }
    size_t idx = started ? ((now - started) / 33) % set->size() : ((now + rf.id * 170) / 33) % set->size();
    const auto& fr = (*set)[idx];
    float s = fabsf(r.sy) > 0.01f ? fabsf(r.sy) : 0.4f;
    int w = (int)(fr.w * s), h = (int)(fr.h * s);
    // Ease towards the last position received (updates come 20 times a second).
    if (!g.placed || fabsf(r.x - g.dx) > 150 || fabsf(r.y - g.dy) > 150) {
        g.dx = r.x;
        g.dy = r.y;
        g.placed = true;
    } else {
        g.dx += (r.x - g.dx) * 0.35f;
        g.dy += (r.y - g.dy) * 0.35f;
    }
    int cx = (int)(g.dx + ox), cy = (int)(g.dy + oy);
    HDC mem = CreateCompatibleDC(dc);
    HGDIOBJ old = SelectObject(mem, r.sx < 0 ? fr.mirrored : fr.bmp);
    BLENDFUNCTION bf{AC_SRC_OVER, 0, 170, AC_SRC_ALPHA};
    AlphaBlend(dc, cx - w / 2, cy - h / 2, w, h, mem, 0, 0, fr.w, fr.h, bf);
    SelectObject(mem, old);
    DeleteDC(mem);
    DrawGameText(dc, kInfoFont, cx, cy - h / 2 - 20, rf.name, kGold, 1);
    if (!g.logged) {
        LOG("drawing %s's fish (%s at %.0f,%.0f)", rf.name.c_str(), r.stage, r.x, r.y);
        g.logged = true;
    }
    if (now - g.lastLog > 2000) {
        LOG("fish of %s at %.0f,%.0f", rf.name.c_str(), r.x, r.y);
        g.lastLog = now;
    }
}

std::string ShortStage(const std::string& st) {
    size_t colon = st.find(':');
    return colon == std::string::npos ? st : st.substr(0, colon);   // "Stage 3"
}

// The race standings at the top right, under the HUD: everyone's score, best first.
void DrawStandings(HDC dc, const std::vector<net::RemoteFish>& others) {
    struct Line {
        std::string name, stage;
        int score;
        bool me;
    };
    std::vector<Line> lines;
    std::string here = CurrentStageName();
    lines.push_back({g_name, "", game::Score(), true});
    for (auto& o : others)
        if (o.ageMs < 5000)
            lines.push_back({o.name, o.state.stage[0] && here != o.state.stage ? ShortStage(o.state.stage) : "", o.state.score, false});
    if (lines.size() < 2) return;
    std::stable_sort(lines.begin(), lines.end(), [](const Line& a, const Line& b) { return a.score > b.score; });
    int y = 80;
    for (size_t i = 0; i < lines.size(); i++, y += 22) {
        const Line& l = lines[i];
        std::string text = std::to_string(i + 1) + ". " + l.name + (l.stage.empty() ? "" : " (" + l.stage + ")") + ": " + FormatScore(l.score);
        DrawGameText(dc, kHudFont, 842, y, text, l.me ? kWhite : kGold, 2);
    }
}

void DrawRooms(HDC dc) {
    g_roomsShown = net::Rooms();
    if (g_roomsShown.size() > (size_t)kRows) g_roomsShown.resize(kRows);
    static size_t lastCount = (size_t)-1;
    if (g_roomsShown.size() != lastCount) {
        LOG("rooms listed: %u", (unsigned)g_roomsShown.size());
        lastCount = g_roomsShown.size();
    }
    if (g_roomsShown.empty()) {
        DrawGameText(dc, kInfoFont, kPopX + kPopW / 2, kPopY + kRowY + 2 * kRowStep + 10, net::Status(), kWhite, 1);
        return;
    }
    for (size_t i = 0; i < g_roomsShown.size(); i++) {
        const net::Room& r = g_roomsShown[i];
        int x = kPopX + kRowX, y = kPopY + kRowY + (int)i * kRowStep;
        DrawGameText(dc, kHudFont, x + 14, y + 7, r.name, kWhite, 0);
        bool full = r.players >= r.max;
        char right[64];
        sprintf_s(right, "%s%d / %d players", r.racing ? "racing, " : "", r.players, r.max);
        DrawGameText(dc, kInfoFont, x + kRowW - 14, y + 10, full ? "full" : right, full ? RGB(255, 170, 150) : kGold, 2);
    }
}

void DrawLobby(HDC dc) {
    auto roster = net::Roster();
    int cx = kPopX + kPopW / 2;
    if (!net::Connected()) {
        DrawGameText(dc, kInfoFont, cx, kPopY + 140, net::Status(), kWhite, 1);
        return;
    }
    std::string room = roster.empty() ? "" : roster[0].name + "'s room";
    char sub[96];
    sprintf_s(sub, "%s  -  %d of %d players", room.c_str(), (int)roster.size(), net::kMaxPlayers);
    DrawGameText(dc, kInfoFont, cx, kPopY + 44, sub, kWhite, 1);
    int me = net::MyId();
    for (int i = 0; i < net::kMaxPlayers; i++) {
        int y = kPopY + 74 + i * 30, x = kPopX + 70;
        if (i >= (int)roster.size()) {
            DrawGameText(dc, kHudFont, x, y, "Open", kWhite, 0, 90);
            continue;
        }
        const net::Player& p = roster[i];
        DrawGameText(dc, kHudFont, x, y, p.name + (p.id == me ? " (you)" : ""), p.id == me ? kWhite : kGold, 0);
        const char* tag = p.id == 0 ? "Host" : p.ready ? "Ready" : "Not ready";
        DrawGameText(dc, kInfoFont, kPopX + kPopW - 70, y + 3, tag, p.id == 0 ? kGold : p.ready ? kGreen : RGB(200, 200, 200), 2);
    }
    int ready = 0;
    for (auto& p : roster) ready += p.id != 0 && p.ready;
    if (g_shown == kLobbyGuest)
        DrawGameText(dc, kInfoFont, cx, kPopY + 240, "Click Ok when you're ready. " + net::HostName() + " starts the race.", kWhite, 1);
    if (g_shown == kLobbyReady)
        DrawGameText(dc, kInfoFont, cx, kPopY + 240, "You're ready. Waiting for " + net::HostName() + " to start the race...", kGreen, 1);
    std::string saved = g_save.ok ? ShortStage(g_save.stageName) + (g_save.mode == 1 ? " (Time Attack)" : "") + ", " +
                                        FormatScore(g_save.keeper[1]) + " points"
                                  : "";
    if ((g_shown == kLobbyGuest || g_shown == kLobbyReady) && g_save.ok)
        DrawGameText(dc, kInfoFont, cx, kPopY + 266, "Your saved race: " + saved, kGold, 1);
    if (g_shown == kLobbyHostSaved) DrawGameText(dc, kInfoFont, kPopX + 228, kPopY + 302, saved, kGold, 1);
    if (IsHostLobby(g_shown) && roster.size() > 1) {
        char line[64];
        sprintf_s(line, "%d of %d ready", ready, (int)roster.size() - 1);
        DrawGameText(dc, kInfoFont, kPopX + 60, kPopY + 342, line, ready == (int)roster.size() - 1 ? kGreen : kWhite, 0);
    }
}

void DrawOverlay(void* display) {
    void* surf = game::Field<void*>(display, game::kBackSurface);
    if (!surf) return;
    using GetDCFn = HRESULT(__stdcall*)(void*, HDC*);
    using ReleaseDCFn = HRESULT(__stdcall*)(void*, HDC);
    void** vt = *(void***)surf;
    HDC dc = nullptr;
    if (FAILED(((GetDCFn)vt[0x44 / 4])(surf, &dc)) || !dc) return;

    switch (g_shown) {
    case kOnline: {
        std::string st = net::Status();
        if (st != "Not connected") DrawGameText(dc, kInfoFont, 427, 266, st, kWhite, 1);
        break;
    }
    case kRooms: DrawRooms(dc); break;
    case kLobbyHost:
    case kLobbyHostSaved:
    case kLobbyGuest:
    case kLobbyReady: DrawLobby(dc); break;
    default:
        if (net::GetRole() == net::Role::Host || net::GetRole() == net::Role::Guest) {
            size_t n = net::Roster().size();
            std::string line = net::Connected()
                                   ? "Online: " + std::to_string(n) + (n == 1 ? " player" : " players") + " in " + net::HostName() + "'s room"
                                   : net::Status();
            DrawGameText(dc, kInfoFont, 427, 458, line, net::Connected() ? kGreen : RGB(255, 225, 170), 1);
        }
    }

    void* stage = game::Stage();
    if (stage && net::Connected()) {
        auto others = net::Remotes();
        std::string here = CurrentStageName();
        for (auto& o : others)
            if (o.ageMs < 2000 && o.state.alive && here == o.state.stage) DrawGhost(dc, o);
        DrawStandings(dc, others);
    }
    if (GetTickCount() < g_toastUntil) DrawGameText(dc, kHudFont, 427, 226, g_toast, kGold, 1);

    ((ReleaseDCFn)vt[0x68 / 4])(surf, dc);
}

// ---- every frame ------------------------------------------------------------------

void SendMyState() {
    DWORD now = GetTickCount();
    if (now - g_lastSend < 50) return;
    g_lastSend = now;
    net::FishState s{};
    void* stage = game::Stage();
    void* p = stage ? game::Field<void*>(stage, game::kStagePlayer) : nullptr;
    if (p) {
        const game::Str& name = *(game::Str*)((char*)stage + game::kStageName);
        strncpy_s(s.stage, name.c_str(), _TRUNCATE);
        s.x = game::Field<float>(p, game::kPosX);
        s.y = game::Field<float>(p, game::kPosY);
        s.sx = game::Field<float>(p, game::kScaleX);
        s.sy = game::Field<float>(p, game::kScaleY);
        s.alive = fabsf(s.sy) > 0.01f;
    }
    s.score = game::Score();
    net::SendState(s);
}

// Log once per stage when the player's fish starts moving (the stage is really running).
void WatchStage() {
    static float lx = 0, ly = 0;
    bool& playing = g_playing;
    void* p = game::Player();
    if (!p) {
        playing = false;
        return;
    }
    float x = game::Field<float>(p, game::kPosX), y = game::Field<float>(p, game::kPosY);
    // The score keeper as the stage begins (kept while its start screen is up).
    static SavedRace atStart;
    int* k = game::Keeper();
    if (!playing && k) {
        memcpy(atStart.keeper, k, sizeof atStart.keeper);
        atStart.mode = *(int*)((char*)k + game::kKeeperMode);
        atStart.stage = game::Field<int>(game::App(), game::kAppStageIndex);
    }
    if (!playing && (fabsf(x - lx) > 0.5f || fabsf(y - ly) > 0.5f) && lx != 0) {
        playing = true;
        const game::Str& name = *(game::Str*)((char*)game::Stage() + game::kStageName);
        LOG("playing: %s", name.c_str());
        // In an online race, remember this stage so the next room can carry on from it.
        if (net::Connected() && k && atStart.keeper[0] > 0) {
            atStart.stageName = name.c_str();
            WriteSave(atStart);
            LOG("saved race: mode %d, stage %d (%s), score %d, lives %d", atStart.mode, atStart.stage, name.c_str(),
                atStart.keeper[1], atStart.keeper[0]);
        }
    }
    static DWORD since = 0;
    if (!playing) since = 0;
    else if (!since) since = GetTickCount();
    else if (since != 1 && GetTickCount() - since > 4000) {
        auto others = net::Remotes();
        if (!others.empty() && others.size() + 1 >= net::Roster().size()) {
            std::string line;
            for (auto& o : others) line += ", " + o.name + " " + std::to_string(o.state.score);
            LOG("scores: mine %d%s (%u players)", game::Score(), line.c_str(), (unsigned)(others.size() + 1));
            since = 1;
        }
    }
    lx = x;
    ly = y;
}

// The room changed: someone joined or left, or the host closed it.
void WatchRoom() {
    std::string e;
    while (net::PopEvent(e))
        if (g_shown == kNoScreen) Toast(e);   // a lobby shows its players already
    bool inRoom = net::GetRole() == net::Role::Host || net::GetRole() == net::Role::Guest;
    if ((g_shown == kLobbyGuest || g_shown == kLobbyReady) && !inRoom) {
        g_ready = false;
        ShowScreen(kOnline);
    }
    // Back in the lobby: the race is over and the room shows as open again.
    if (IsHostLobby(g_shown)) net::SetRacing(false);
}

void Tour() {
    // FFMOD_AUTO=tour|timetour: start a stage, then pause it (tools/test_screens.py
    // takes screenshots along the way).
    DWORD t = GetTickCount() - g_firstFrame;
    static int step = 0;
    if (step == 0 && t > 4000) {
        RunAction(g_auto == "timetour" ? "timeGame" : "newGame");
        LOG("tour: stage start screen");
        step = 1;
    } else if (step == 1 && t > 9000) {
        RunAction("stageStart");
        step = 2;
    } else if (step == 2 && t > 15000) {
        LOG("tour: playing");
        step = 3;
    } else if (step == 3 && t > 18000 && g_auto != "play") {
        HWND w = FindWindowA(nullptr, "Feeding Frenzy");
        PostMessageA(w, WM_KEYDOWN, 'P', 0);
        PostMessageA(w, WM_CHAR, 'p', 0);
        PostMessageA(w, WM_KEYUP, 'P', 0);
        LOG("tour: paused");
        step = 4;
    }
}

int g_autoPlayers = 2;   // FFMOD_PLAYERS: the host starts the race when this many are in and ready
std::string g_autoStart = "onlineGoNew";   // FFMOD_START: which Go the host clicks

void AutoPilot() {
    // FFMOD_AUTO=host|join: used by tools/test_online.py to play every side on one PC.
    if (g_auto == "tour" || g_auto == "timetour" || g_auto == "play") {
        Tour();
        return;
    }
    DWORD t = GetTickCount() - g_firstFrame;
    static int step = 0;
    static DWORD at = 0;
    if (step == 0 && t > 4000) {
        RunAction("online");
        step = 1;
    } else if (step == 1 && t > 5000) {
        RunAction(g_auto == "host" ? "onlineHost" : "onlineJoin");
        step = 2;
    } else if (step == 2 && g_auto == "host") {
        auto roster = net::Roster();
        int ready = 0;
        for (auto& p : roster) ready += p.ready;
        if ((int)roster.size() >= g_autoPlayers && ready == (int)roster.size()) {
            LOG("auto: everyone is ready (%d players)", (int)roster.size());
            at = GetTickCount();
            step = 3;
        }
    } else if (step == 3 && GetTickCount() - at > 2500) {
        RunAction(g_autoStart);
        at = GetTickCount();
        step = 4;
    } else if (step == 4 && GetTickCount() - at > 5000) {
        RunAction("stageStart");
        step = 5;
    } else if (step == 2 && g_auto == "join" && g_shown == kRooms && !g_roomsShown.empty()) {
        at = GetTickCount();
        step = 6;
    } else if (step == 6 && GetTickCount() - at > 1500) {
        RunAction("onlineRoom0");
        at = GetTickCount();
        step = 7;
    } else if (step == 7 && net::Connected() && GetTickCount() - at > 1500) {
        RunAction("onlineReady");
        step = 8;
    }
}

void __fastcall PresentHook(void* display, void* /*edx*/) {
    if (!g_firstFrame) g_firstFrame = GetTickCount();
    std::string a;
    while (net::PopAction(a)) {
        g_runningRemote = true;
        RunAction(a);
        g_runningRemote = false;
    }
    FollowLate();
    if (!g_auto.empty()) AutoPilot();
    if (net::Connected()) SendMyState();
    WatchStage();
    WatchRoom();
    DrawOverlay(display);
    g_origPresent(display);
}

// ---- setup ------------------------------------------------------------------------

void* SwapSlot(uintptr_t slot, void* fn) {
    DWORD old;
    VirtualProtect((void*)slot, 4, PAGE_READWRITE, &old);
    void* prev = *(void**)slot;
    *(void**)slot = fn;
    VirtualProtect((void*)slot, 4, old, &old);
    return prev;
}

void Init(HMODULE self) {
    wchar_t path[MAX_PATH];
    GetModuleFileNameW(nullptr, path, MAX_PATH);
    g_dir = path;
    g_dir = g_dir.substr(0, g_dir.find_last_of(L"\\/") + 1);
    g_log = _wfsopen((g_dir + L"ffmod.log").c_str(), L"w", _SH_DENYNO);

    char ini[MAX_PATH];
    WideCharToMultiByte(CP_ACP, 0, (g_dir + L"ffmod.ini").c_str(), -1, ini, MAX_PATH, nullptr, nullptr);
    g_ini = ini;
    g_save = LoadSave();
    char buf[256];
    DWORD nameLen = sizeof buf;
    if (!GetUserNameA(buf, &nameLen)) strcpy_s(buf, "Player");
    char v[256];
    GetPrivateProfileStringA("online", "name", buf, v, sizeof v, ini);
    g_name = v;
    GetPrivateProfileStringA("online", "host", "", v, sizeof v, ini);
    g_hostAddress = v;
    if (GetEnvironmentVariableA("FFMOD_AUTO", v, sizeof v)) g_auto = v;
    if (GetEnvironmentVariableA("FFMOD_NAME", v, sizeof v)) g_name = v;
    if (GetEnvironmentVariableA("FFMOD_HOST", v, sizeof v)) g_hostAddress = v;
    if (GetEnvironmentVariableA("FFMOD_PLAYERS", v, sizeof v)) g_autoPlayers = atoi(v);
    if (GetEnvironmentVariableA("FFMOD_START", v, sizeof v)) g_autoStart = v;
    LOG("ffmod loaded: name=%s host=%s auto=%s", g_name.c_str(), g_hostAddress.c_str(), g_auto.c_str());
    if (g_save.ok) LOG("saved race: mode %d, stage %d (%s), score %d, lives %d", g_save.mode, g_save.stage, g_save.stageName.c_str(), g_save.keeper[1], g_save.keeper[0]);

    if (!archive::Open(g_dir + L"FFArchive.saf")) LOG("could not read FFArchive.saf");

    g_origAction = (game::ActionFn)SwapSlot(game::kActionSlot, (void*)&ActionHook);
    g_origPresent = (game::PresentFn)SwapSlot(game::kPresentSlot, (void*)&PresentHook);
    g_origStageAction = (game::ActionFn)SwapSlot(game::kStageActionSlot, (void*)&StageActionHook);
    LOG("hooks in place");
    (void)self;
}

}  // namespace

void LogLine(const char* fmt, ...) {
    if (!g_log) return;
    SYSTEMTIME t;
    GetLocalTime(&t);
    fprintf(g_log, "%02d:%02d:%02d.%03d ", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    va_list ap;
    va_start(ap, fmt);
    vfprintf(g_log, fmt, ap);
    va_end(ap);
    fputc('\n', g_log);
    fflush(g_log);
}

BOOL WINAPI DllMain(HINSTANCE inst, DWORD reason, LPVOID) {
    if (reason == DLL_PROCESS_ATTACH) {
        DisableThreadLibraryCalls(inst);
        Init(inst);
    } else if (reason == DLL_PROCESS_DETACH) {
        net::Shutdown();
        LOG("ffmod unloaded");
    }
    return TRUE;
}

extern "C" __declspec(dllexport) void ffmod_ping() {}
