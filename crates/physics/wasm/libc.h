// The little of a C library that Box3D and Box2D need on wasm32-unknown-unknown, which has none.
// Memory comes from Rust (src/wasm.rs); files and printing do nothing.
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdarg.h>

void* dumb_wasm_alloc( size_t size, size_t align );
void dumb_wasm_free( void* p );
