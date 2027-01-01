#pragma once
#define INFINITY __builtin_inff()
#define NAN __builtin_nanf( "" )
#define isnan( x ) __builtin_isnan( x )
#define isinf( x ) __builtin_isinf( x )
#define isfinite( x ) __builtin_isfinite( x )
// These are single WebAssembly instructions.
#define sqrtf __builtin_sqrtf
#define floorf __builtin_floorf
#define ceilf __builtin_ceilf
#define fabsf __builtin_fabsf
#define truncf __builtin_truncf
#define rintf __builtin_rintf
// Exact for floats: the quotient and the product fit in a double.
static inline float remainderf( float x, float y )
{
	double n = __builtin_rint( (double)x / y );
	return (float)( (double)x - n * (double)y );
}
