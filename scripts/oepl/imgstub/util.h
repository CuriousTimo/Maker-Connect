// Host stand-in for util.h (makeimage.cpp calls util::printLargestFreeBlock after a failed malloc only)
#pragma once
#include <Arduino.h>
namespace util {
inline void printLargestFreeBlock() {}
}  // namespace util
