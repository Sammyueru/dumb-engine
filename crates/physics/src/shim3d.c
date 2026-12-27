// The slice of Box3D the engine uses, with plain-typed signatures.
#include "box3d/box3d.h"
#include "box3d/collision.h"
#include <string.h>

typedef struct { float pos[3], rot[4], lin[3], ang[3]; uint64_t user; uint64_t body; } DumbMove3;
typedef struct { uint64_t a, b; int32_t begin, sensor; } DumbContact;

static uint64_t packBody(b3BodyId id) { return b3StoreBodyId(id); }
static b3BodyId unpackBody(uint64_t v) { return b3LoadBodyId(v); }
static b3Vec3 v3(const float* v) { return (b3Vec3){v[0], v[1], v[2]}; }
static b3Pos p3(const float* v) { return (b3Pos){v[0], v[1], v[2]}; }
static b3Quat q4(const float* q) { return (b3Quat){{q[0], q[1], q[2]}, q[3]}; }

uint32_t dumb3_world_create(const float* gravity, int workers) {
	b3WorldDef def = b3DefaultWorldDef();
	def.gravity = v3(gravity);
	def.workerCount = workers;
	return b3StoreWorldId(b3CreateWorld(&def));
}
void dumb3_world_destroy(uint32_t w) { b3DestroyWorld(b3LoadWorldId(w)); }
void dumb3_world_gravity(uint32_t w, const float* g) { b3World_SetGravity(b3LoadWorldId(w), v3(g)); }
void dumb3_world_step(uint32_t w, float dt, int substeps) { b3World_Step(b3LoadWorldId(w), dt, substeps); }

uint64_t dumb3_body_create(uint32_t w, int kind, const float* pos, const float* rot, const float* lin, const float* ang,
						   float gravityScale, float linDamp, float angDamp, int lockRot, int bullet, uint64_t user) {
	static const b3BodyType kinds[3] = {b3_dynamicBody, b3_staticBody, b3_kinematicBody};
	b3BodyDef def = b3DefaultBodyDef();
	def.type = kinds[kind < 0 || kind > 2 ? 1 : kind];
	def.position = p3(pos);
	def.rotation = q4(rot);
	def.linearVelocity = v3(lin);
	def.angularVelocity = v3(ang);
	def.gravityScale = gravityScale;
	def.linearDamping = linDamp;
	def.angularDamping = angDamp;
	def.fixedRotation = lockRot != 0;
	def.isBullet = bullet != 0;
	def.userData = (void*)(uintptr_t)user;
	return packBody(b3CreateBody(b3LoadWorldId(w), &def));
}
void dumb3_body_destroy(uint64_t b) { if (b3Body_IsValid(unpackBody(b))) b3DestroyBody(unpackBody(b)); }

static b3ShapeDef shapeDef(float density, float friction, float restitution, int sensor) {
	b3ShapeDef def = b3DefaultShapeDef();
	def.density = density;
	def.baseMaterial.friction = friction;
	def.baseMaterial.restitution = restitution;
	def.isSensor = sensor != 0;
	def.enableSensorEvents = true;
	def.enableContactEvents = true;
	return def;
}
// kind: 0 box (half extents), 1 sphere (radius), 2 capsule along Y (radius, half segment)
int dumb3_shape_primitive(uint64_t body, int kind, const float* size, const float* off, float density, float friction, float rest, int sensor) {
	b3BodyId b = unpackBody(body);
	b3ShapeDef def = shapeDef(density, friction, rest, sensor);
	b3Vec3 o = v3(off);
	if (kind == 0) {
		b3BoxHull hull = b3MakeOffsetBoxHull(size[0], size[1], size[2], o);
		return b3Shape_IsValid(b3CreateHullShape(b, &def, &hull.base));
	}
	if (kind == 1) {
		b3Sphere s = {o, size[0]};
		return b3Shape_IsValid(b3CreateSphereShape(b, &def, &s));
	}
	b3Capsule c = {{o.x, o.y - size[1], o.z}, {o.x, o.y + size[1], o.z}, size[0]};
	return b3Shape_IsValid(b3CreateCapsuleShape(b, &def, &c));
}
int dumb3_shape_hull(uint64_t body, const float* points, int count, float density, float friction, float rest, int sensor) {
	b3HullData* hull = b3CreateHull((const b3Vec3*)points, count, 32);
	if (hull == NULL) return 0;
	b3ShapeDef def = shapeDef(density, friction, rest, sensor);
	int ok = b3Shape_IsValid(b3CreateHullShape(unpackBody(body), &def, hull));
	b3DestroyHull(hull);
	return ok;
}
// The returned mesh must outlive the body; free it with dumb3_mesh_destroy.
void* dumb3_shape_mesh(uint64_t body, const float* points, int count, const int32_t* indices, int tris, float friction, float rest) {
	b3MeshDef md;
	memset(&md, 0, sizeof md);
	md.vertices = (b3Vec3*)points;
	md.stride = sizeof(b3Vec3);
	md.indices = (int32_t*)indices;
	md.vertexCount = count;
	md.triangleCount = tris;
	md.identifyEdges = true;
	b3MeshData* mesh = b3CreateMesh(&md, NULL, 0);
	if (mesh == NULL) return NULL;
	b3ShapeDef def = shapeDef(0, friction, rest, 0);
	b3CreateMeshShape(unpackBody(body), &def, mesh, (b3Vec3){1, 1, 1});
	return mesh;
}
void dumb3_mesh_destroy(void* mesh) { b3DestroyMesh((b3MeshData*)mesh); }

void dumb3_body_teleport(uint64_t b, const float* pos, const float* rot) {
	b3Body_SetTransform(unpackBody(b), p3(pos), q4(rot));
	b3Body_SetAwake(unpackBody(b), true);
}
void dumb3_body_target(uint64_t b, const float* pos, const float* rot, float dt) {
	b3Body_SetTargetTransform(unpackBody(b), (b3WorldTransform){p3(pos), q4(rot)}, dt, true);
}
void dumb3_body_velocity(uint64_t b, const float* lin, const float* ang) {
	b3Body_SetLinearVelocity(unpackBody(b), v3(lin));
	b3Body_SetAngularVelocity(unpackBody(b), v3(ang));
	b3Body_SetAwake(unpackBody(b), true);
}
void dumb3_body_push(uint64_t body, int kind, const float* v) {
	b3BodyId b = unpackBody(body);
	switch (kind) {
		case 0: b3Body_ApplyForceToCenter(b, v3(v), true); break;
		case 1: b3Body_ApplyLinearImpulseToCenter(b, v3(v), true); break;
		case 2: b3Body_ApplyTorque(b, v3(v), true); break;
		default: b3Body_ApplyAngularImpulse(b, v3(v), true); break;
	}
}

// Copies bodies that moved in the last step.
int dumb3_moves(uint32_t w, int from, DumbMove3* out, int cap) {
	b3BodyEvents ev = b3World_GetBodyEvents(b3LoadWorldId(w));
	int n = 0;
	for (int i = from; i < ev.moveCount && n < cap; ++i, ++n) {
		const b3BodyMoveEvent* m = ev.moveEvents + i;
		b3Vec3 lin = b3Body_GetLinearVelocity(m->bodyId), ang = b3Body_GetAngularVelocity(m->bodyId);
		out[n] = (DumbMove3){
			{(float)m->transform.p.x, (float)m->transform.p.y, (float)m->transform.p.z},
			{m->transform.q.v.x, m->transform.q.v.y, m->transform.q.v.z, m->transform.q.s},
			{lin.x, lin.y, lin.z}, {ang.x, ang.y, ang.z}, (uint64_t)(uintptr_t)m->userData, packBody(m->bodyId)};
	}
	return n;
}

static uint64_t shapeUser(b3ShapeId s) {
	return b3Shape_IsValid(s) ? (uint64_t)(uintptr_t)b3Body_GetUserData(b3Shape_GetBody(s)) : UINT64_MAX;
}
int dumb3_contacts(uint32_t w, int from, DumbContact* out, int cap) {
	b3ContactEvents c = b3World_GetContactEvents(b3LoadWorldId(w));
	b3SensorEvents s = b3World_GetSensorEvents(b3LoadWorldId(w));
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

// out: point, normal, fraction
int dumb3_raycast(uint32_t w, const float* o, const float* ray, float* out, uint64_t* user) {
	b3RayResult r = b3World_CastRayClosest(b3LoadWorldId(w), p3(o), v3(ray), b3DefaultQueryFilter());
	if (!r.hit) return 0;
	out[0] = (float)r.point.x, out[1] = (float)r.point.y, out[2] = (float)r.point.z;
	out[3] = r.normal.x, out[4] = r.normal.y, out[5] = r.normal.z, out[6] = r.fraction;
	*user = shapeUser(r.shapeId);
	return 1;
}
