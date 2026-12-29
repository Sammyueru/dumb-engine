// The Dumb Engine C ABI, version 4. Mirrors crates/engine/src/capi.rs; change both together.
// Works from C, C++ and Swift. A module exports:
//     void dumb_module_c(const DumbApi *api, DumbApp *app);
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct DumbApp DumbApp;
typedef struct DumbWorld DumbWorld;

typedef struct { uint32_t index, generation; } DumbEntity;
typedef struct { const uint8_t *ptr; size_t len; } DumbStr; // UTF-8, not null-terminated

enum DumbKind {
	DUMB_F32, DUMB_I32, DUMB_U32, DUMB_BOOL, DUMB_VEC2, DUMB_VEC3, DUMB_VEC4,
	DUMB_QUAT, DUMB_COLOR, DUMB_STR, DUMB_ASSET, DUMB_ENTITY,
};
typedef struct { DumbStr name; uint32_t kind, offset; } DumbField;

typedef struct {
	bool active;
	float position[3], rotation[4];
	float select, grab;
	float stick[2];
} DumbHand;

typedef struct {
	uint32_t status; // 0 offline, 1 connecting, 2 host, 3 client
	uint32_t me, peers, joined, left, messages;
	DumbStr ticket, error; // valid until the system ends
} DumbNet;
typedef struct { uint32_t from; DumbStr name; const uint8_t *data; size_t len; } DumbMessage;

typedef void (*DumbSystem)(DumbWorld *world, void *ctx);
typedef void (*DumbChunk)(void *ctx, size_t rows, const DumbEntity *entities, void *const *columns);

// A model that is being described. The function gets the bytes of a component, and lists parts with add_solid.
typedef struct DumbModel DumbModel;
typedef void (*DumbBody)(DumbModel *model, const void *component, void *ctx);

// What add_solid adds, with the numbers it needs. Shapes put a part on a stack. The others take the last ones off,
// and put one back. See docs/usr/models.md for what they do.
enum DumbSolid {
	DUMB_CUBOID,     // x, y, z, radius
	DUMB_LATHE,      // two for each point
	DUMB_SPHERE,     // radius
	DUMB_CAPSULE,    // radius, height
	DUMB_TORUS,      // radius, tube
	DUMB_PLANE,      // x, z
	DUMB_EXTRUDE,    // depth, two for each point
	DUMB_TUBE,       // start, end, three for each point
	DUMB_SURFACE,    // three for each point; ints: columns
	DUMB_TRIANGLES,  // three for each point; ints: three for each triangle
	DUMB_OFFSET,     // x, y, z
	DUMB_ROTATE,     // x, y, z, w
	DUMB_STRETCH,    // x, y, z
	DUMB_ANCHOR,     // x, y, z
	DUMB_TINT,       // r, g, b, a
	DUMB_SEGMENTS,   // ints: count
	DUMB_FLAT,
	DUMB_TEXTURE,    // text: path
	DUMB_TILE,       // metres
	DUMB_UV,         // left, top, width, height
	DUMB_GROUP,      // ints: how many parts
	DUMB_STACK,      // direction x, y, z, spacing; ints: how many parts
	DUMB_SUBTRACT,   // takes two
	DUMB_INTERSECT,  // takes two
	DUMB_BONE,       // text: name
	DUMB_SKIN,       // softness
};

typedef struct DumbApi {
	uint32_t version;
	// Returns the component id, or UINT32_MAX if the layout is invalid.
	uint32_t (*register_component)(DumbApp *, DumbStr name, uint32_t size, uint32_t align, const DumbField *fields, size_t count, const void *defaults);
	// stage: 0 start, 1 pre-update, 2 fixed update, 3 update, 4 post-update.
	void (*add_system)(DumbApp *, uint32_t stage, DumbStr name, DumbSystem, void *ctx);
	uint32_t (*component_id)(DumbWorld *, DumbStr name);
	uint32_t (*component_size)(DumbWorld *, uint32_t id);
	// Do not spawn, despawn, or add or remove components inside the callback.
	void (*for_each_chunk)(DumbWorld *, const uint32_t *ids, const bool *write, size_t count, DumbChunk, void *ctx);
	DumbEntity (*spawn)(DumbWorld *);
	bool (*despawn)(DumbWorld *, DumbEntity);
	bool (*insert)(DumbWorld *, DumbEntity, uint32_t id, const void *data);
	bool (*remove)(DumbWorld *, DumbEntity, uint32_t id);
	// Null if absent. Valid until the next structural change; pass write to mark it changed.
	void *(*get)(DumbWorld *, DumbEntity, uint32_t id, bool write);
	uint32_t (*intern)(DumbWorld *, DumbStr);
	DumbStr (*string)(DumbWorld *, uint32_t);
	void (*time)(DumbWorld *, float *dt, double *elapsed);
	void (*log)(DumbWorld *, uint32_t level, DumbStr);
	bool (*key)(DumbWorld *, DumbStr name, bool pressed_this_frame);
	void (*movement)(DumbWorld *, float out[2]);
	DumbHand (*hand)(DumbWorld *, uint32_t hand);
	// kind: 0 force, 1 impulse, 2 torque, 3 angular impulse.
	void (*push)(DumbWorld *, DumbEntity, uint32_t kind, const float v[3]);
	// out: point, normal, fraction. Entity index is UINT32_MAX on a miss.
	DumbEntity (*raycast)(DumbWorld *, const float origin[3], const float ray[3], float out[7]);
	DumbEntity (*find)(DumbWorld *, DumbStr name);
	DumbEntity (*instantiate)(DumbWorld *, DumbStr scene, const float position[3]);
	void (*change_scene)(DumbWorld *, DumbStr scene);
	uint32_t (*translate)(DumbWorld *, DumbStr key); // an interned string
	void (*set_language)(DumbWorld *, DumbStr code);
	void (*net_host)(DumbWorld *, uint16_t port, uint32_t max_players);
	void (*net_join)(DumbWorld *, DumbStr ticket);
	void (*net_leave)(DumbWorld *);
	void (*net_send)(DumbWorld *, int32_t to, DumbStr name, const uint8_t *data, size_t len); // to: -1 everybody else
	DumbNet (*net_state)(DumbWorld *);
	uint32_t (*net_peer)(DumbWorld *, uint32_t list, uint32_t index); // list: 0 all, 1 joined, 2 left
	void (*net_own)(DumbWorld *, DumbEntity, uint32_t owner);
	DumbMessage (*net_message)(DumbWorld *, uint32_t index);
	// Gives a component a model, which follows its fields. Registering the component again removes it.
	void (*set_body)(DumbApp *, uint32_t id, DumbBody, void *ctx);
	void (*add_solid)(DumbModel *, uint32_t what, const float *numbers, size_t count, const uint32_t *ints, size_t int_count, DumbStr text);
	void (*add_joints)(DumbWorld *, DumbEntity model);
	DumbEntity (*joint)(DumbWorld *, DumbEntity model, DumbStr bone); // index is UINT32_MAX if there is none
	float (*noise)(const float position[3]);
	// what: 0 clicked, 1 changed, 2 hovered, 3 pressed, 4 focused, 5 whether the pointer is on anything.
	bool (*ui)(DumbWorld *, DumbEntity, uint32_t what);
} DumbApi;

#ifdef __cplusplus
}
#endif
