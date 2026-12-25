#ifndef STDIO_H
#define STDIO_H

#include <stddef.h>

typedef struct {
  int handle;
} FILE;

FILE *fopen(const char *name, const char *mode);
int fclose(FILE *file);
size_t fread(void *to, size_t size, size_t count, FILE *file);
size_t fwrite(const void *from, size_t size, size_t count, FILE *file);

#endif
