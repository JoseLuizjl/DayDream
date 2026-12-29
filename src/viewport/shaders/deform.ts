export const MAX_SHAPES = 68;

/**
 * Expression morphs and eyelid clearance. `guard_lids` in
 * `crates/daydream-core/src/evaluate.rs` applies the same lid rule on the CPU.
 */
export const deform = /* glsl */ `
precision highp sampler2DArray;
uniform sampler2DArray uMorphPosition;
uniform sampler2DArray uMorphNormal;
uniform int uMorphWidth;
uniform int uMorphCount;
uniform vec2 uMorph[${MAX_SHAPES}];
uniform vec4 uEyes[2];
uniform vec2 uLidClosed;
in float aGuard;

void deform(inout vec3 p, inout vec3 n) {
  ivec2 texel = ivec2(gl_VertexID % uMorphWidth, gl_VertexID / uMorphWidth);
  for (int i = 0; i < uMorphCount; i++) {
    ivec3 at = ivec3(texel, int(uMorph[i].x));
    p += texelFetch(uMorphPosition, at, 0).xyz * (uMorph[i].y * 1e-3);
    n += texelFetch(uMorphNormal, at, 0).xyz * uMorph[i].y;
  }
  if (aGuard != 0.0) {
    int eye = aGuard > 0.0 ? 0 : 1;
    vec3 d = p - uEyes[eye].xyz;
    float len = length(d);
    float closed = eye == 0 ? uLidClosed.x : uLidClosed.y;
    float bulge = 0.105 * smoothstep(0.90, 0.985, d.z / len) * smoothstep(0.0, 0.3, closed);
    float clear = uEyes[eye].w * (abs(aGuard) + bulge);
    if (len < clear) p = uEyes[eye].xyz + d * (clear / len);
  }
  n = normalize(n);
}
`;
