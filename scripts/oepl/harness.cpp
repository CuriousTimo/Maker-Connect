// Runs OpenEPaperLink's own oepl-radio-v2.h and ESP32_AP-Flasher/src/v2transport.cpp (fb76dc8,
// included unchanged) on the host, driven by the same script as crates/oepl/examples/v2_check.rs.
// Built and run by scripts/oepl-audit-check.py. The radio is a fake: its answers are scheduled per
// frame the S3 writes; the clock moves only in vTaskDelay. CC BY-NC-SA 4.0 as the code it runs.
//
// Script (one op per line, hex without spaces, "-" = empty):
//   crc HEX | enc HEX | dec HEX MAX | build TYPE SEQ FLAGS HEX | check HEX | layout | consts
//   reset                                    fresh link state, clock 1000, nothing on the line
//   reply K DELAY TYPE SEQ|w FLAGS HEX       after the K-th frame we write, the radio sends a frame
//                                            DELAY ms later (seq w = the seq of that K-th frame)
//   replyraw K DELAY HEX                     the same with raw bytes
//   feed DELAY TYPE SEQ FLAGS HEX | feedraw DELAY HEX   bytes from the radio, DELAY ms from now
//   idle N                                   N passes of vTaskDelay(1) (the reader task's loop)
//   request TYPE HEX | block VER OFFSET TOTAL HEX
#include <Arduino.h>
#include <cstddef>
#include <iostream>
#include <sstream>
#define private public
#include V2_CPP
#undef private

// --- what v2transport.cpp needs from the rest of the AP ------------------------------------------
SemaphoreHandle_t txActive = (void*)1;
volatile uint32_t lastAPActivity = 0;
struct APInfoS apInfo;
struct espSetChannelPower curChannel = {0, 11, 10};
uint32_t radioTxFrames, radioRxFrames;
Config config;
std::vector<tagRecord*> tagDB;
RadioTransport* radioTransport = nullptr;
RadioTransport* legacyRadioTransport() { return nullptr; }
bool sendChannelPower(struct espSetChannelPower*) { return true; }
void addCRC(void*, uint8_t) {}  // the in-process checksum byte: not compared
LogPort Serial;
RadioPort Serial1;

static uint32_t clk = 1000;
static int writes = 0;
struct Sched { int k; uint32_t delay; std::vector<uint8_t> bytes; bool waitSeq; int type, flags; };
static std::vector<Sched> replies;
struct Byte { uint32_t at; uint8_t b; };
static std::vector<Byte> line;  // FIFO, as a UART
static size_t lineAt = 0;

static std::string hex(const uint8_t* p, size_t n) {
    std::string s; char b[3];
    for (size_t i = 0; i < n; i++) { snprintf(b, 3, "%02x", p[i]); s += b; }
    return s.empty() ? "-" : s;
}
static std::vector<uint8_t> unhex(const std::string& h) {
    std::vector<uint8_t> v;
    if (h == "-") return v;
    for (size_t i = 0; i + 1 < h.size(); i += 2) v.push_back((uint8_t)std::stoi(h.substr(i, 2), nullptr, 16));
    return v;
}
static void schedule(uint32_t delay, const std::vector<uint8_t>& b) {
    for (uint8_t c : b) line.push_back({clk + delay, c});
}
static std::vector<uint8_t> frame(int type, int seq, int flags, const std::vector<uint8_t>& p) {
    uint8_t wire[V2_MAX_FRAME_COBS + 1];
    size_t n = v2BuildFrame(type, seq, flags, p.data(), p.size(), wire);
    return std::vector<uint8_t>(wire, wire + n);
}

uint32_t millis() { return clk; }
void vTaskDelay(uint32_t t) {
    clk += t;
    v2Transport.onIdle();  // rxSerialTask (serialap.cpp:290-293)
    while (Serial1.available()) v2Transport.onByte(Serial1.read());
}
void logBytes(const uint8_t* p, size_t n) {
    std::string s((const char*)p, n), e;
    for (char c : s) e += c == '\r' ? std::string("\\r") : c == '\n' ? std::string("\\n") : std::string(1, c);
    printf("log %s\n", e.c_str());
}
void RadioPort::write(const uint8_t* p, size_t n) {
    writes++;
    printf("w %d t=%u %s\n", writes, clk, hex(p, n).c_str());
    uint8_t raw[V2_MAX_FRAME_RAW];
    int seq = v2CobsDecode(p, n - 1, raw, sizeof raw) >= 3 ? raw[1] : 0;
    for (auto& r : replies) {
        if (r.k != writes) continue;
        schedule(r.delay, r.waitSeq ? frame(r.type, seq, r.flags, r.bytes) : r.bytes);
    }
}
int RadioPort::available() { return lineAt < line.size() && line[lineAt].at <= clk; }
uint8_t RadioPort::read() { return line[lineAt++].b; }

void addRXQueue(uint8_t* data, uint8_t len, uint8_t type) {
    switch (type) {
        case RX_CMD_ADR: {
            auto* e = (espAvailDataReq*)data;
            printf("ev ADR src=%s adr=%s\n", hex(e->src, 8).c_str(), hex((uint8_t*)&e->adr, sizeof(e->adr)).c_str());
            break;
        }
        case RX_CMD_RQB: {
            auto* e = (espBlockRequest*)data;
            printf("ev RQB ver=%llu blockId=%u src=%s\n", (unsigned long long)e->ver, e->blockId, hex(e->src, 8).c_str());
            break;
        }
        case RX_CMD_XFC:
        case RX_CMD_XTO: {
            auto* e = (espXferComplete*)data;
            printf("ev %s src=%s\n", type == RX_CMD_XFC ? "XFC" : "XTO", hex(e->src, 8).c_str());
            break;
        }
        case RX_CMD_TRD: {
            auto* e = (espTagReturnData*)data;
            printf("ev TRD src=%s len=%u data=%s\n", hex(e->src, 8).c_str(), e->len, hex((uint8_t*)&e->returnData, e->len).c_str());
            break;
        }
        case RX_CMD_BLS: {
            auto* b = (v2BlockServed*)data;
            printf("ev BLS mac=%s dataVer=%llu blockId=%u partsRequested=%u framesSent=%u lateMs=%d\n", hex(b->mac, 8).c_str(),
                   (unsigned long long)b->dataVer, b->blockId, b->partsRequested, b->framesSent, b->lateMs);
            break;
        }
        default: printf("ev %u len=%u\n", type, len);
    }
    free(data);
}

// --- layout and constants, from the reference's own header ---------------------------------------
#define F(s, f) printf(" %s@%zu+%zu", #f, offsetof(struct s, f), sizeof(((struct s*)0)->f))
#define S(s) printf("%s %zu", #s, sizeof(struct s))
static void layout() {
    S(v2Header); F(v2Header, type); F(v2Header, seq); F(v2Header, flags); puts("");
    S(v2Hello); F(v2Hello, protoMajor); F(v2Hello, protoMinor); F(v2Hello, wantedCaps); puts("");
    S(v2SetConfig); F(v2SetConfig, channel); F(v2SetConfig, subghzChannel); F(v2SetConfig, txPowerDbm); F(v2SetConfig, flags); F(v2SetConfig, ledBrightness); F(v2SetConfig, subghzSpeed); puts("");
    S(v2SetPending); F(v2SetPending, mac); F(v2SetPending, dataVer); F(v2SetPending, dataSize); F(v2SetPending, dataType); F(v2SetPending, dataTypeArg); F(v2SetPending, nextCheckin); F(v2SetPending, ttlMin); F(v2SetPending, flags); puts("");
    S(v2CancelPending); F(v2CancelPending, mac); puts("");
    S(v2DataChunk); F(v2DataChunk, dataVer); F(v2DataChunk, offset); F(v2DataChunk, totalSize); puts("");
    S(v2DataDrop); F(v2DataDrop, dataVer); puts("");
    S(v2HelloReply); F(v2HelloReply, protoMajor); F(v2HelloReply, protoMinor); F(v2HelloReply, fwVersion); F(v2HelloReply, hwType); F(v2HelloReply, mac); F(v2HelloReply, caps); F(v2HelloReply, maxPayload); F(v2HelloReply, cacheKb); F(v2HelloReply, pendingSlots); puts("");
    S(v2Status); F(v2Status, uptimeMs); F(v2Status, channel); F(v2Status, subghzChannel); F(v2Status, txPowerDbm); F(v2Status, lastResetReason); F(v2Status, pending); F(v2Status, pendingIdle); F(v2Status, cacheUsedKb); F(v2Status, rxFrames); F(v2Status, txFrames); F(v2Status, lateRequestsSkipped); F(v2Status, serialCrcErrors); F(v2Status, serialOverflows); F(v2Status, retransmits); F(v2Status, eventsQueued); puts("");
    S(v2Checkin); F(v2Checkin, mac); F(v2Checkin, timestampUs); F(v2Checkin, rssi); F(v2Checkin, lqi); F(v2Checkin, radio); F(v2Checkin, channel); F(v2Checkin, pan); F(v2Checkin, kind); F(v2Checkin, answeredVer); F(v2Checkin, answeredType); F(v2Checkin, adr); puts("");
    S(v2DataNeeded); F(v2DataNeeded, mac); F(v2DataNeeded, dataVer); F(v2DataNeeded, offset); F(v2DataNeeded, length); F(v2DataNeeded, pleaseWaitMs); puts("");
    S(v2BlockServed); F(v2BlockServed, mac); F(v2BlockServed, dataVer); F(v2BlockServed, blockId); F(v2BlockServed, partsRequested); F(v2BlockServed, framesSent); F(v2BlockServed, lateMs); puts("");
    S(v2XferEnd); F(v2XferEnd, mac); F(v2XferEnd, dataVer); puts("");
    S(v2TagReturnData); F(v2TagReturnData, mac); F(v2TagReturnData, timestampUs); F(v2TagReturnData, rssi); F(v2TagReturnData, lqi); puts("");
    S(v2Log); F(v2Log, level); puts("");
    S(v2Nak); F(v2Nak, code); puts("");
}
#define C(n) printf("%s=%lld\n", #n, (long long)(n))
static void consts() {
    C(V2_PROTO_MAJOR); C(V2_PROTO_MINOR); C(V2_BAUD); C(V2_MAX_PAYLOAD); C(V2_MAX_FRAME_RAW); C(V2_MAX_FRAME_COBS);
    C(V2_CHUNK_MAX); C(V2_BLOCK_SIZE); C(V2_ACK_TIMEOUT_MS); C(V2_RETRIES); C(V2_CHUNK_WINDOW); C(V2_HEARTBEAT_MS);
    C(V2_SWITCH_DELAY_MS); C(V2_FLAG_RESPONSE); C(V2_FLAG_RETRANSMIT);
    C(V2_HELLO); C(V2_HEARTBEAT); C(V2_SET_CONFIG); C(V2_SET_PENDING); C(V2_CANCEL_PENDING); C(V2_DATA_CHUNK);
    C(V2_DATA_DROP); C(V2_GET_STATS); C(V2_ALLOW_CLEAR); C(V2_ALLOW_ADD); C(V2_ALLOW_REMOVE); C(V2_CHECKIN);
    C(V2_DATA_NEEDED); C(V2_BLOCK_SERVED); C(V2_XFER_COMPLETE); C(V2_XFER_TIMEOUT); C(V2_TAG_RETURN_DATA); C(V2_LOG);
    C(V2_ACK); C(V2_NAK); C(V2_HELLO_REPLY); C(V2_STATUS);
    C(V2_NAK_UNKNOWN_TYPE); C(V2_NAK_BAD_LENGTH); C(V2_NAK_INVALID_PARAM); C(V2_NAK_NO_SLOT); C(V2_NAK_NO_CACHE_SPACE); C(V2_NAK_BUSY);
    C(V2_CAP_FRAMING); C(V2_CAP_BLOCK_CACHE); C(V2_CAP_SUBGHZ); C(V2_CAP_TAG_RETURN_DATA); C(V2_CAP_RESERVED_BAUD);
    C(V2_CAP_LOG); C(V2_CAP_ALLOW_LIST); C(V2_RADIO_24GHZ); C(V2_RADIO_SUBGHZ);
    C(V2_CFG_UNCHANGED_U8); C(V2_CFG_UNCHANGED_POWER); C(V2_CFG_LOG_FRAMES); C(V2_CFG_LOCK_MASK); C(V2_CFG_LOCK_SHIFT);
    C(V2_LOCK_OFF); C(V2_LOCK_LOCKED); C(V2_LOCK_LEARNING); C(V2_SUBGHZ_SPEED_250K); C(V2_SUBGHZ_SPEED_38K);
    C(V2_SET_CONFIG_MIN_LEN); C(V2_PENDING_DATA_FOLLOWS); C(V2_ALLOW_MAX_MACS); C(V2_NO_SUBGHZ_CHANNEL);
    C(V2_CHECKIN_FULL); C(V2_CHECKIN_SHORT);
}

int main() {
    std::string l;
    v2Transport.writeMutex = xSemaphoreCreateMutex();
    while (std::getline(std::cin, l)) {
        std::istringstream in(l);
        std::string op, h;
        in >> op;
        if (op == "crc") {
            in >> h; auto v = unhex(h);
            printf("%04x\n", v2Crc16(v.data(), v.size()));
        } else if (op == "enc") {
            in >> h; auto v = unhex(h);
            std::vector<uint8_t> d(v.size() + v.size() / 254 + 1);
            size_t n = v2CobsEncode(v.data(), v.size(), d.data());
            printf("%s\n", hex(d.data(), n).c_str());
        } else if (op == "dec") {
            size_t max; in >> h >> max; auto v = unhex(h);
            std::vector<uint8_t> d(max + 1);
            int n = v2CobsDecode(v.data(), v.size(), d.data(), max);
            if (n < 0) puts("-1"); else printf("%d %s\n", n, hex(d.data(), n).c_str());
        } else if (op == "build") {
            int t, s, f; in >> t >> s >> f >> h; auto v = unhex(h);
            uint8_t wire[V2_MAX_FRAME_COBS + 1 + 64];
            size_t n = v2BuildFrame(t, s, f, v.data(), v.size(), wire);
            printf("%zu %s\n", n, hex(wire, n).c_str());
        } else if (op == "check") {
            in >> h; auto v = unhex(h);
            printf("%d\n", v2CheckFrame(v.data(), (int)v.size()) ? 1 : 0);
        } else if (op == "layout") {
            layout();
        } else if (op == "consts") {
            consts();
        } else if (op == "reset") {
            clk = 1000; writes = 0; replies.clear(); line.clear(); lineAt = 0;
            v2Transport.rxLen = 0; v2Transport.rxDiscard = false; v2Transport.lastByteMs = 0;
            v2Transport.lastEventSeq = -1; v2Transport.txSeq = 0; v2Transport.dataNeededMs = 0;
            for (auto& s : v2Transport.out) s = v2Outstanding{};
            lastAPActivity = 0;
            puts("reset");
        } else if (op == "reply" || op == "replyraw") {
            int k; uint32_t d; in >> k >> d;
            Sched r{k, d, {}, false, 0, 0};
            if (op == "replyraw") { in >> h; r.bytes = unhex(h); }
            else {
                std::string s; in >> r.type >> s >> r.flags >> h; auto p = unhex(h);
                if (s == "w") { r.waitSeq = true; r.bytes = p; }
                else r.bytes = frame(r.type, std::stoi(s), r.flags, p);
            }
            replies.push_back(r);
        } else if (op == "feed") {
            uint32_t d; int t, s, f; in >> d >> t >> s >> f >> h;
            schedule(d, frame(t, s, f, unhex(h)));
        } else if (op == "feedraw") {
            uint32_t d; in >> d >> h;
            schedule(d, unhex(h));
        } else if (op == "idle") {
            int n; in >> n;
            for (int i = 0; i < n; i++) vTaskDelay(1);
        } else if (op == "request") {
            int t; in >> t >> h; auto p = unhex(h);
            uint8_t respType = 0, resp[48], respLen = 0;
            bool ok = v2Transport.request(t, p.data(), p.size(), &respType, resp, &respLen);
            printf("ret %d %u %s t=%u\n", ok, respType, hex(resp, respLen).c_str(), clk);
        } else if (op == "block") {
            unsigned long long ver; uint32_t off, tot; in >> ver >> off >> tot >> h; auto p = unhex(h);
            uint16_t c = v2Transport.sendBlock(p.data(), p.size(), ver, off, tot);
            printf("ret %u t=%u\n", c, clk);
        }
        fflush(stdout);
    }
}
