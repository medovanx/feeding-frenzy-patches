#include "net.h"

#include <winsock2.h>
#include <ws2tcpip.h>

#include <atomic>
#include <cstring>
#include <deque>
#include <mutex>
#include <thread>

#include "log.h"

#pragma comment(lib, "ws2_32.lib")

namespace net {

namespace {
constexpr uint16_t kUdpPort = 47321;
constexpr uint16_t kTcpPort = 47322;
constexpr char kMagic[] = "FFLAN1";
enum : uint8_t { kHello = 1, kAction = 2, kState = 3, kBye = 4 };

std::mutex g_lock;
std::string g_status = "Not connected";
std::string g_peer;
std::string g_myName;
Role g_role = Role::None;
std::atomic<bool> g_connected{false};
std::atomic<bool> g_stop{false};
std::atomic<SOCKET> g_sock{INVALID_SOCKET};
std::thread g_thread;
std::mutex g_sendLock;
std::deque<std::string> g_actions;
FishState g_remote{};
DWORD g_remoteTime = 0;
bool g_haveRemote = false;

void SetStatus(const std::string& s) {
    std::lock_guard<std::mutex> g(g_lock);
    if (g_status != s) LOG("net: %s", s.c_str());
    g_status = s;
}

bool WsaUp() {
    static bool up = false;
    if (!up) {
        WSADATA w;
        up = WSAStartup(MAKEWORD(2, 2), &w) == 0;
    }
    return up;
}

bool SendRaw(SOCKET s, uint8_t type, const void* data, uint16_t len) {
    std::lock_guard<std::mutex> g(g_sendLock);
    char hdr[3];
    uint16_t total = (uint16_t)(len + 1);
    memcpy(hdr, &total, 2);
    hdr[2] = (char)type;
    if (send(s, hdr, 3, 0) != 3) return false;
    return len == 0 || send(s, (const char*)data, len, 0) == len;
}

bool RecvAll(SOCKET s, char* buf, int len) {
    while (len > 0) {
        int n = recv(s, buf, len, 0);
        if (n <= 0) return false;
        buf += n;
        len -= n;
    }
    return true;
}

std::string LocalAddresses() {
    char host[256];
    if (gethostname(host, sizeof host) != 0) return "";
    addrinfo hints{}, *res = nullptr;
    hints.ai_family = AF_INET;
    if (getaddrinfo(host, nullptr, &hints, &res) != 0) return "";
    std::string out;
    for (auto* p = res; p; p = p->ai_next) {
        char ip[64];
        inet_ntop(AF_INET, &((sockaddr_in*)p->ai_addr)->sin_addr, ip, sizeof ip);
        if (!out.empty()) out += ", ";
        out += ip;
    }
    freeaddrinfo(res);
    return out;
}

// Talk to the other side until the connection drops.
void Session(SOCKET s) {
    BOOL nd = TRUE;
    setsockopt(s, IPPROTO_TCP, TCP_NODELAY, (const char*)&nd, sizeof nd);
    g_sock = s;
    SendRaw(s, kHello, g_myName.data(), (uint16_t)g_myName.size());
    g_connected = true;
    while (!g_stop) {
        char hdr[3];
        if (!RecvAll(s, hdr, 3)) break;
        uint16_t total;
        memcpy(&total, hdr, 2);
        uint8_t type = (uint8_t)hdr[2];
        std::string body(total - 1, '\0');
        if (total > 1 && !RecvAll(s, &body[0], total - 1)) break;
        if (type == kHello) {
            {
                std::lock_guard<std::mutex> g(g_lock);
                g_peer = body;
            }
            SetStatus("Connected to " + body);
        } else if (type == kAction) {
            std::lock_guard<std::mutex> g(g_lock);
            g_actions.push_back(body);
        } else if (type == kState && body.size() == sizeof(FishState)) {
            std::lock_guard<std::mutex> g(g_lock);
            memcpy(&g_remote, body.data(), sizeof g_remote);
            g_remote.stage[sizeof g_remote.stage - 1] = 0;
            g_remoteTime = GetTickCount();
            g_haveRemote = true;
        } else if (type == kBye) {
            break;
        }
    }
    g_connected = false;
    g_sock = INVALID_SOCKET;
    closesocket(s);
    {
        std::lock_guard<std::mutex> g(g_lock);
        g_haveRemote = false;
    }
    if (!g_stop) SetStatus(PeerName().empty() ? "Connection lost" : PeerName() + " left the game");
}

void HostThread() {
    SOCKET ls = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    BOOL yes = TRUE;
    setsockopt(ls, SOL_SOCKET, SO_REUSEADDR, (const char*)&yes, sizeof yes);
    sockaddr_in a{};
    a.sin_family = AF_INET;
    a.sin_port = htons(kTcpPort);
    a.sin_addr.s_addr = INADDR_ANY;
    if (bind(ls, (sockaddr*)&a, sizeof a) != 0 || listen(ls, 1) != 0) {
        SetStatus("Could not open port 47322 (is another game hosting?)");
        closesocket(ls);
        return;
    }
    SOCKET us = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
    setsockopt(us, SOL_SOCKET, SO_BROADCAST, (const char*)&yes, sizeof yes);
    std::string announce = std::string(kMagic) + "|" + g_myName + "|" + std::to_string(kTcpPort);
    std::string addrs = LocalAddresses();
    SetStatus("Hosting on " + (addrs.empty() ? std::string("this PC") : addrs) + " - waiting for a player");
    while (!g_stop) {
        for (const char* dst : {"255.255.255.255", "127.0.0.1"}) {
            sockaddr_in b{};
            b.sin_family = AF_INET;
            b.sin_port = htons(kUdpPort);
            inet_pton(AF_INET, dst, &b.sin_addr);
            sendto(us, announce.data(), (int)announce.size(), 0, (sockaddr*)&b, sizeof b);
        }
        fd_set rs;
        FD_ZERO(&rs);
        FD_SET(ls, &rs);
        timeval tv{1, 0};
        if (select(0, &rs, nullptr, nullptr, &tv) > 0) {
            SOCKET c = accept(ls, nullptr, nullptr);
            if (c != INVALID_SOCKET) {
                SetStatus("A player is joining...");
                Session(c);
                if (g_stop) break;
                SetStatus("Hosting on " + (addrs.empty() ? std::string("this PC") : addrs) + " - waiting for a player");
            }
        }
    }
    closesocket(us);
    closesocket(ls);
}

SOCKET ConnectTo(const std::string& host, uint16_t port) {
    addrinfo hints{}, *res = nullptr;
    hints.ai_family = AF_INET;
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(host.c_str(), std::to_string(port).c_str(), &hints, &res) != 0) return INVALID_SOCKET;
    SOCKET s = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (connect(s, res->ai_addr, (int)res->ai_addrlen) != 0) {
        closesocket(s);
        s = INVALID_SOCKET;
    }
    freeaddrinfo(res);
    return s;
}

void JoinThread(std::string hostAddress) {
    while (!g_stop) {
        std::string host = hostAddress;
        uint16_t port = kTcpPort;
        if (host.empty()) {
            SetStatus("Looking for a game on your network...");
            SOCKET us = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
            BOOL yes = TRUE;
            setsockopt(us, SOL_SOCKET, SO_REUSEADDR, (const char*)&yes, sizeof yes);
            sockaddr_in a{};
            a.sin_family = AF_INET;
            a.sin_port = htons(kUdpPort);
            a.sin_addr.s_addr = INADDR_ANY;
            bind(us, (sockaddr*)&a, sizeof a);
            while (!g_stop && host.empty()) {
                fd_set rs;
                FD_ZERO(&rs);
                FD_SET(us, &rs);
                timeval tv{0, 500000};
                if (select(0, &rs, nullptr, nullptr, &tv) <= 0) continue;
                char buf[256];
                sockaddr_in from{};
                int fl = sizeof from;
                int n = recvfrom(us, buf, sizeof buf - 1, 0, (sockaddr*)&from, &fl);
                if (n <= 0) continue;
                buf[n] = 0;
                std::string msg(buf);
                if (msg.rfind(std::string(kMagic) + "|", 0) != 0) continue;
                size_t p1 = msg.find('|'), p2 = msg.find('|', p1 + 1);
                if (p2 != std::string::npos) port = (uint16_t)atoi(msg.c_str() + p2 + 1);
                char ip[64];
                inet_ntop(AF_INET, &from.sin_addr, ip, sizeof ip);
                host = ip;
                SetStatus("Found " + msg.substr(p1 + 1, p2 - p1 - 1) + " at " + host);
            }
            closesocket(us);
            if (g_stop) break;
        } else {
            SetStatus("Connecting to " + host + "...");
        }
        SOCKET s = ConnectTo(host, port);
        if (s == INVALID_SOCKET) {
            SetStatus("Could not reach " + host + " - trying again");
            Sleep(1500);
            continue;
        }
        Session(s);
        if (g_stop) break;
        Sleep(1000);
    }
}

void Start(Role role, const std::string& name, const std::string& host) {
    Stop();
    if (!WsaUp()) {
        SetStatus("Networking is not available");
        return;
    }
    g_stop = false;
    g_myName = name;
    g_role = role;
    {
        std::lock_guard<std::mutex> g(g_lock);
        g_peer.clear();
        g_actions.clear();
        g_haveRemote = false;
    }
    if (role == Role::Host)
        g_thread = std::thread(HostThread);
    else
        g_thread = std::thread(JoinThread, host);
}
}  // namespace

void HostStart(const std::string& myName) { Start(Role::Host, myName, ""); }
void JoinStart(const std::string& myName, const std::string& host) { Start(Role::Guest, myName, host); }

void Stop() {
    if (!g_thread.joinable()) return;
    g_stop = true;
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) {
        SendRaw(s, kBye, nullptr, 0);
        shutdown(s, SD_BOTH);
    }
    g_thread.join();
    g_role = Role::None;
    g_connected = false;
    SetStatus("Not connected");
}

void Shutdown() {
    g_stop = true;
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) shutdown(s, SD_BOTH);
    if (g_thread.joinable()) g_thread.detach();
}

Role GetRole() { return g_role; }
bool Connected() { return g_connected; }

std::string Status() {
    std::lock_guard<std::mutex> g(g_lock);
    return g_status;
}

std::string PeerName() {
    std::lock_guard<std::mutex> g(g_lock);
    return g_peer;
}

void SendAction(const std::string& action) {
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) SendRaw(s, kAction, action.data(), (uint16_t)action.size());
}

bool PopAction(std::string& action) {
    std::lock_guard<std::mutex> g(g_lock);
    if (g_actions.empty()) return false;
    action = g_actions.front();
    g_actions.pop_front();
    return true;
}

void SendState(const FishState& st) {
    SOCKET s = g_sock;
    if (s != INVALID_SOCKET) SendRaw(s, kState, &st, sizeof st);
}

bool Remote(FishState& out, uint32_t& ageMs) {
    std::lock_guard<std::mutex> g(g_lock);
    if (!g_haveRemote) return false;
    out = g_remote;
    ageMs = GetTickCount() - g_remoteTime;
    return true;
}

}  // namespace net
