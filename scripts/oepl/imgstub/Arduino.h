// Host stand-in for the Arduino calls of OpenEPaperLink's makeimage.cpp, miniz-oepl.cpp, and the
// lines of tag_db.cpp and contentmanager.cpp that scripts/oepl/image.cpp runs (image proof,
// scripts/oepl-image-check.py). The clock stands still; the log port prints "log ..." lines.
#pragma once
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <string>
#include <vector>

inline uint32_t millis() { return 0; }
#define PROGMEM
#define portMAX_DELAY 0xFFFFFFFFu
typedef void* SemaphoreHandle_t;
inline SemaphoreHandle_t xSemaphoreCreateMutex() { return (void*)1; }
inline bool xSemaphoreTake(SemaphoreHandle_t, uint32_t) { return true; }
inline bool xSemaphoreGive(SemaphoreHandle_t) { return true; }
inline void* ps_malloc(size_t n) { return malloc(n); }
inline void* ps_realloc(void* p, size_t n) { return realloc(p, n); }

class String : public std::string {
   public:
    String(const char* s = "") : std::string(s ? s : "") {}
    String(const std::string& s) : std::string(s) {}
    String(long v) : std::string(std::to_string(v)) {}
    String(unsigned long v) : std::string(std::to_string(v)) {}
    String(int v) : std::string(std::to_string(v)) {}
    String(unsigned v) : std::string(std::to_string(v)) {}
    bool startsWith(const char* p) const { return rfind(p, 0) == 0; }
    bool endsWith(const char* p) const { size_t n = strlen(p); return size() >= n && compare(size() - n, n, p) == 0; }
};
inline String operator+(const char* a, const String& b) { return String(std::string(a) + std::string(b)); }
inline String operator+(const String& a, const char* b) { return String(std::string(a) + b); }
inline String operator+(const String& a, const String& b) { return String(std::string(a) + std::string(b)); }
struct IPAddress {
    IPAddress(int, int, int, int) {}
};

void logBytes(const uint8_t* p, size_t n);
struct LogPort {
    void print(const char* s) { logBytes((const uint8_t*)s, strlen(s)); }
    void println(const char* s) { std::string t = std::string(s) + "\r\n"; logBytes((const uint8_t*)t.data(), t.size()); }
    void println(const String& s) { println(s.c_str()); }
    void printf(const char* f, ...) {
        char b[512];
        va_list a;
        va_start(a, f);
        int n = vsnprintf(b, sizeof b, f, a);
        va_end(a);
        logBytes((const uint8_t*)b, (size_t)n);
    }
};
extern LogPort Serial;

// Print/Stream, as LockedFile (storage.h) derives from Stream
struct Print {
    virtual size_t write(uint8_t c) = 0;
    virtual size_t write(const uint8_t* b, size_t n) = 0;
    virtual ~Print() {}
};
struct Stream : Print {
    virtual int available() = 0;
    virtual int read() = 0;
    virtual int peek() = 0;
};
