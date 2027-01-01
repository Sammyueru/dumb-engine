#pragma once
#include "libc.h"
static inline void* malloc( size_t n ) { return dumb_wasm_alloc( n, 16 ); }
static inline void* aligned_alloc( size_t align, size_t n ) { return dumb_wasm_alloc( n, align ); }
static inline void free( void* p ) { dumb_wasm_free( p ); }
static inline void abort( void ) { __builtin_trap(); }
