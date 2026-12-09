// Host stand-in for FS.h. Writing: one file in memory (what spr2buffer writes to fileout), with seek.
// Reading: "/tagtypes/XX.json" from the directory in $OEPL_TAGTYPES (getHwType, tag_db.cpp:484-486),
// read by ArduinoJson as a custom reader (read, readBytes).
#pragma once
#include <Arduino.h>
#include <fstream>
#include <sstream>
extern std::vector<uint8_t> harnessFile;
namespace fs {
struct File {
    bool open = false, writing = false;
    size_t pos = 0;
    std::string rd;
    explicit operator bool() const { return open; }
    size_t write(const uint8_t* b, size_t n) {
        if (harnessFile.size() < pos + n) harnessFile.resize(pos + n);
        memcpy(harnessFile.data() + pos, b, n);
        pos += n;
        return n;
    }
    bool seek(uint32_t p) { pos = p; return true; }
    int read() { return pos < rd.size() ? (uint8_t)rd[pos++] : -1; }
    size_t readBytes(char* b, size_t n) {
        size_t k = std::min(n, rd.size() - pos);
        memcpy(b, rd.data() + pos, k);
        pos += k;
        return k;
    }
    void close() { open = false; }
};
struct FS {
    File open(const String& path, const char* mode) {
        File f;
        if (mode[0] == 'w') {
            harnessFile.clear();
            f.open = f.writing = true;
            return f;
        }
        std::ifstream in(std::string(getenv("OEPL_TAGTYPES")) + path.substr(path.rfind('/')), std::ios::binary);
        if (!in) return f;
        std::stringstream s;
        s << in.rdbuf();
        f.rd = s.str();
        f.open = true;
        return f;
    }
};
}  // namespace fs
using fs::File;
