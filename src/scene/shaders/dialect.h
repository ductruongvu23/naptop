#define vec2 float2
#define vec3 float3
#define vec4 float4
#define ivec2 int2
#define ivec3 int3
#define ivec4 int4
#define uvec2 uint2
#define uvec3 uint3
#define uvec4 uint4
#define bvec2 bool2
#define bvec3 bool3
#define bvec4 bool4
#define mat2 float2x2
#define mat3 float3x3
#define mat4 float4x4
#define mat4x3 float4x3
#define mix lerp
#define fract frac
#define dFdx ddx
#define dFdy ddy
#define inversesqrt rsqrt
#define texSample2D(t, uv) t.Sample(t##SamplerState, uv)
#define texSample2DLod(t, uv, l) t.SampleLevel(t##SamplerState, uv, l)
#define texture2D(t, uv) t.Sample(t##SamplerState, uv)
#define texture2DLod(t, uv, l) t.SampleLevel(t##SamplerState, uv, l)
#define texSample2DCompare(t, uv, d) t.SampleCmpLevelZero(t##SamplerState, uv, d)
#define CAST2(x) ((float2)(x))
#define CAST3(x) ((float3)(x))
#define CAST4(x) ((float4)(x))
#define CAST3X3(x) ((float3x3)(x))
#define CASTU(x) ((uint)(x))
#define CASTI(x) ((int)(x))
#define CASTF(x) ((float)(x))
