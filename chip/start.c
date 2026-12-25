/* Starts a program on an emulated Cortex-M4 and gives it the few C library functions it needs. Files are read and
   written on the computer that runs the emulator, through Arm's semihosting. */
#include <math.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

enum { OPEN = 0x01, CLOSE = 0x02, WRITE = 0x05, READ = 0x06, EXIT = 0x20 };
enum { READ_BINARY = 1, WRITE_BINARY = 5 };
enum { STOPPED_ON_PURPOSE = 0x20026 };

static int ask_computer(int request, const void *details) {
  register int r0 __asm__("r0") = request;
  register const void *r1 __asm__("r1") = details;
  __asm__ volatile("bkpt 0xAB" : "+r"(r0) : "r"(r1) : "memory");
  return r0;
}

void exit(int status) {
  const uint32_t details[] = {STOPPED_ON_PURPOSE, (uint32_t)status};
  ask_computer(EXIT, details);
  for (;;) {
  }
}

FILE *fopen(const char *name, const char *mode) {
  static FILE files[2];
  static size_t used;
  size_t length = 0;
  while (name[length]) length++;
  const uint32_t details[] = {(uint32_t)name, mode[0] == 'r' ? READ_BINARY : WRITE_BINARY, length};
  FILE *file = &files[used++];
  file->handle = ask_computer(OPEN, details);
  return file->handle < 0 ? NULL : file;
}

int fclose(FILE *file) {
  const uint32_t details[] = {(uint32_t)file->handle};
  return ask_computer(CLOSE, details);
}

/* Both requests answer with the number of bytes that are still missing. */
size_t fread(void *to, size_t size, size_t count, FILE *file) {
  const uint32_t details[] = {(uint32_t)file->handle, (uint32_t)to, size * count};
  return ask_computer(READ, details) == 0 ? count : 0;
}

size_t fwrite(const void *from, size_t size, size_t count, FILE *file) {
  const uint32_t details[] = {(uint32_t)file->handle, (uint32_t)from, size * count};
  if (ask_computer(WRITE, details) != 0) exit(1);
  return count;
}

/* From 2^23 on, a float has no digits after the point. */
float floorf(float x) {
  if (!(fabsf(x) < 8388608.0f)) return x;
  const float toward_zero = (float)(int32_t)x;
  if (toward_zero == x) return x; /* and so -0 stays -0 */
  return toward_zero > x ? toward_zero - 1.0f : toward_zero;
}

/* The compiler may call these on its own to copy or clear a struct. */
void *memcpy(void *restrict to, const void *restrict from, size_t size) {
  for (size_t k = 0; k < size; k++) ((volatile char *)to)[k] = ((const char *)from)[k];
  return to;
}

void *memset(void *to, int value, size_t size) {
  for (size_t k = 0; k < size; k++) ((volatile char *)to)[k] = (char)value;
  return to;
}

int main(int count, char **files);

static void reset(void) {
  /* The floating-point unit is off until the program asks for it. */
  volatile uint32_t *const coprocessor_access = (uint32_t *)0xE000ED88;
  *coprocessor_access |= 0xFu << 20;
  __asm__ volatile("dsb\nisb");
  char *files[] = {"", "inputs.bin", "outputs.bin"};
  exit(main(3, files));
}

static void fault(void) { exit(2); }

extern char stack_top[];
__attribute__((section(".vectors"), used)) static void (*const vectors[])(void) = {
    (void (*)(void))stack_top, reset, fault, fault, fault, fault, fault,
};
