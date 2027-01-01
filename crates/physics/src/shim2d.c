// The slice of Box2D the engine uses, with plain-typed signatures. Mirrors shim3d.c.
#include "box2d/box2d.h"
#include "box2d/collision.h"

typedef struct { float pos[2], cs[2], lin[2], ang; uint32_t pad; uint64_t user; uint64_t body; } DumbMove2;
typedef struct { uint64_t a, b; int32_t begin, sensor; } DumbContact;

static b2BodyId unpackBody(uint64_t v) { return b2LoadBodyId(v); }
static b2Vec2 v2(const float* v) { return (b2Vec2){v[0], v[1]}; }
static b2Pos p2(const float* v) { return (b2Pos){v[0], v[1]}; }
static b2Rot r2(const float* v) { return (b2Rot){v[0], v[1]}; }

uint32_t dumb2_world_create(const float* gravity) {
	b2WorldDef def = b2DefaultWorldDef();
	def.gravity = v2(gravity);
	return b2StoreWorldId(b2CreateWorld(&def));
}
void dumb2_world_destroy(uint32_t w) { b2DestroyWorld(b2LoadWorldId(w)); }
void dumb2_world_gravity(uint32_t w, const float* g) { b2World_SetGravity(b2LoadWorldId(w), v2(g)); }
void dumb2_world_step(uint32_t w, float dt, int substeps) { b2World_Step(b2LoadWorldId(w), dt, substeps); }

uint64_t dumb2_body_create(uint32_t w, int kind, const float* pos, const float* cs, const float* lin, float ang,
						   float gravityScale, float linDamp, float angDamp, int lockRot, int bullet, uint64_t user) {
	static const b2BodyType kinds[3] = {b2_dynamicBody, b2_staticBody, b2_kinematicBody};
	b2BodyDef def = b2DefaultBodyDef();
	def.type = kinds[kind < 0 || kind > 2 ? 1 : kind];
	def.position = p2(pos);
	def.rotation = r2(cs);
	def.linearVelocity = v2(lin);
	def.angularVelocity = ang;
	def.gravityScale = gravityScale;
	def.linearDamping = linDamp;
	def.angularDamping = angDamp;
	def.isRotationFixed = lockRot != 0;
	def.isBullet = bullet != 0;
	def.userData = (void*)(uintptr_t)user;
	return b2StoreBodyId(b2CreateBody(b2LoadWorldId(w), &def));
}
void dumb2_body_destroy(uint64_t b) { if (b2Body_IsValid(unpackBody(b))) b2DestroyBody(unpackBody(b)); }

int dumb2_shape(uint64_t body, int kind, const float* size, const float* off, float density, float friction, float rest, int sensor) {
	b2BodyId b = unpackBody(body);
	b2ShapeDef def = b2DefaultShapeDef();
	def.density = density;
	def.material.friction = friction;
	def.material.restitution = rest;
	def.isSensor = sensor != 0;
	def.enableSensorEvents = true;
	def.enableContactEvents = true;
	b2Vec2 o = v2(off);
	if (kind == 0) {
		b2Polygon p = b2MakeOffsetBox(size[0], size[1], o, b2Rot_identity);
		return b2Shape_IsValid(b2CreatePolygonShape(b, &def, &p));
	}
	if (kind == 1) {
		b2Circle c = {o, size[0]};
		return b2Shape_IsValid(b2CreateCircleShape(b, &def, &c));
	}
	b2Capsule c = {{o.x, o.y - size[1]}, {o.x, o.y + size[1]}, size[0]};
	return b2Shape_IsValid(b2CreateCapsuleShape(b, &def, &c));
}

void dumb2_body_teleport(uint64_t b, const float* pos, const float* cs) {
	b2Body_SetTransform(unpackBody(b), (b2WorldTransform){p2(pos), r2(cs)});
	b2Body_SetAwake(unpackBody(b), true);
}
void dumb2_body_target(uint64_t b, const float* pos, const float* cs, float dt) {
	b2Body_SetTargetTransform(unpackBody(b), (b2WorldTransform){p2(pos), r2(cs)}, dt, true);
}
void dumb2_body_velocity(uint64_t b, const float* lin, float ang) {
	b2Body_SetLinearVelocity(unpackBody(b), v2(lin));
	b2Body_SetAngularVelocity(unpackBody(b), ang);
	b2Body_SetAwake(unpackBody(b), true);
}
void dumb2_body_push(uint64_t body, int kind, const float* v) {
	b2BodyId b = unpackBody(body);
	switch (kind) {
		case 0: b2Body_ApplyForceToCenter(b, v2(v), true); break;
		case 1: b2Body_ApplyLinearImpulseToCenter(b, v2(v), true); break;
		case 2: b2Body_ApplyTorque(b, v[2], true); break;
		default: b2Body_ApplyAngularImpulse(b, v[2], true); break;
	}
}

int dumb2_moves(uint32_t w, int from, DumbMove2* out, int cap) {
	b2BodyEvents ev = b2World_GetBodyEvents(b2LoadWorldId(w));
	int n = 0;
	for (int i = from; i < ev.moveCount && n < cap; ++i, ++n) {
		const b2BodyMoveEvent* m = ev.moveEvents + i;
		b2Vec2 lin = b2Body_GetLinearVelocity(m->bodyId);
		out[n] = (DumbMove2){{(float)m->transform.p.x, (float)m->transform.p.y}, {m->transform.q.c, m->transform.q.s},
							 {lin.x, lin.y}, b2Body_GetAngularVelocity(m->bodyId), 0,
							 (uint64_t)(uintptr_t)m->userData, b2StoreBodyId(m->bodyId)};
	}
	return n;
}

static uint64_t shapeUser(b2ShapeId s) {
	return b2Shape_IsValid(s) ? (uint64_t)(uintptr_t)b2Body_GetUserData(b2Shape_GetBody(s)) : UINT64_MAX;
}
int dumb2_contacts(uint32_t w, int from, DumbContact* out, int cap) {
	b2ContactEvents c = b2World_GetContactEvents(b2LoadWorldId(w));
	b2SensorEvents s = b2World_GetSensorEvents(b2LoadWorldId(w));
	int n = 0, i = 0;
#define EMIT(count, arr, A, B, BEGIN, SENSOR)                                                                       \
	for (int k = 0; k < (count); ++k, ++i)                                                                          \
		if (i >= from && n < cap) out[n++] = (DumbContact){shapeUser((arr)[k].A), shapeUser((arr)[k].B), BEGIN, SENSOR};
	EMIT(c.beginCount, c.beginEvents, shapeIdA, shapeIdB, 1, 0)
	EMIT(c.endCount, c.endEvents, shapeIdA, shapeIdB, 0, 0)
	EMIT(s.beginCount, s.beginEvents, sensorShapeId, visitorShapeId, 1, 1)
	EMIT(s.endCount, s.endEvents, sensorShapeId, visitorShapeId, 0, 1)
	return n;
}

int dumb2_raycast(uint32_t w, const float* o, const float* ray, float* out, uint64_t* user) {
	b2RayResult r = b2World_CastRayClosest(b2LoadWorldId(w), p2(o), v2(ray), b2DefaultQueryFilter());
	if (!r.hit) return 0;
	out[0] = (float)r.point.x, out[1] = (float)r.point.y, out[2] = r.normal.x, out[3] = r.normal.y, out[4] = r.fraction;
	*user = shapeUser(r.shapeId);
	return 1;
}
