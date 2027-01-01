#pragma once
#include "libc.h"
typedef struct FILE FILE;
#define stderr ( (FILE*)0 )
#define stdout ( (FILE*)0 )
#define SEEK_SET 0
#define SEEK_CUR 1
#define SEEK_END 2
static inline FILE* fopen( const char* p, const char* m ) { (void)p, (void)m; return 0; }
static inline int fclose( FILE* f ) { (void)f; return 0; }
static inline size_t fread( void* b, size_t s, size_t n, FILE* f ) { (void)b, (void)s, (void)n, (void)f; return 0; }
static inline size_t fwrite( const void* b, size_t s, size_t n, FILE* f ) { (void)b, (void)s, (void)n, (void)f; return 0; }
static inline int fseek( FILE* f, long o, int w ) { (void)f, (void)o, (void)w; return -1; }
static inline long ftell( FILE* f ) { (void)f; return -1; }
static inline int fflush( FILE* f ) { (void)f; return 0; }
static inline int printf( const char* f, ... ) { (void)f; return 0; }
static inline int fprintf( FILE* s, const char* f, ... ) { (void)s, (void)f; return 0; }
static inline int fscanf( FILE* s, const char* f, ... ) { (void)s, (void)f; return -1; }
static inline int vsnprintf( char* b, size_t n, const char* f, va_list a ) { (void)f, (void)a; if ( n ) b[0] = 0; return 0; }
static inline int snprintf( char* b, size_t n, const char* f, ... ) { (void)f; if ( n ) b[0] = 0; return 0; }
