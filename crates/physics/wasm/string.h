#pragma once
#include "libc.h"
#define memcpy __builtin_memcpy
#define memmove __builtin_memmove
#define memset __builtin_memset
#define memcmp __builtin_memcmp
static inline size_t strlen( const char* s ) { size_t n = 0; while ( s[n] ) n++; return n; }
static inline int strcmp( const char* a, const char* b )
{
	while ( *a && *a == *b ) a++, b++;
	return (unsigned char)*a - (unsigned char)*b;
}
static inline char* strncpy( char* d, const char* s, size_t n )
{
	size_t i = 0;
	for ( ; i < n && s[i]; i++ ) d[i] = s[i];
	for ( ; i < n; i++ ) d[i] = 0;
	return d;
}
