// LAN session between two players: one hosts, one joins.
//
// The host announces itself on UDP port 47321 (broadcast, once a second) and listens on
// TCP 47322. The guest either waits for an announcement or connects to an address it was
// given. Over TCP they exchange short messages: [u16 length][u8 type][payload].
#pragma once
#include <cstdint>
#include <string>

namespace net {

enum class Role { None, Host, Guest };

struct FishState {
    char stage[64];   // stage friendly name; empty when not in a stage
    float x, y;       // world position
    float sx, sy;     // scale; sx < 0 means facing right
    int32_t score;
    uint8_t alive;
    uint8_t mode;     // 0 normal, 1 time attack
};

void HostStart(const std::string& myName);
void JoinStart(const std::string& myName, const std::string& hostAddress);  // address empty: find on LAN
void Stop();
void Shutdown();   // the game is closing: let the network thread go without waiting

Role GetRole();
bool Connected();
std::string Status();      // one line for the screen
std::string PeerName();

void SendAction(const std::string& action);
bool PopAction(std::string& action);   // actions the other side asked this game to run

void SendState(const FishState& s);
bool Remote(FishState& out, uint32_t& ageMs);

}  // namespace net
