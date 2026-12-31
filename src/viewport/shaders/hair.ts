import { lamps, lighting, pixel, SHADOW_DEPTH } from "./lighting";

export const POINTS_WIDTH = 2048;
/** Largest optical depth in the packed light data; `light.rs` has the same. */
export const DEPTH = 12;
/** Hairs crossed per drawn strand: fewer strands are drawn than people have. `light.rs` has the same. */
export const CROSSING = 1.6;

const fetch = /* glsl */ `
ivec2 cell(int k) { return ivec2(k % ${POINTS_WIDTH}, k / ${POINTS_WIDTH}); }
`;

/**
 * Moves every strand point with its guides or with the skin under its root.
 * `place` in `crates/daydream-core/src/groom/carry.rs` is the same on the CPU.
 */
export const poseFragment = /* glsl */ `
precision highp float;
precision highp int;
uniform highp sampler2D uRest;
uniform highp sampler2D uStrand;
uniform highp sampler2D uRoots;
uniform highp sampler2D uGuides;
uniform highp sampler2D uPose;
uniform int uPer;
uniform int uCount;
uniform int uGuidePer;
uniform int uPoseOffset;
uniform int uAttach;
uniform float uCurlRadius;
out vec4 outPoint;
${fetch}
vec3 turn(vec4 q, vec3 p) {
  return p + 2.0 * cross(q.xyz, cross(q.xyz, p) + q.w * p);
}

vec3 carried(vec3 p, int guide, float x) {
  int j = min(int(x), uGuidePer - 2);
  float f = x - float(j);
  int rest = guide * uGuidePer + j;
  int now = (uPoseOffset + rest * 2);
  vec4 a = texelFetch(uPose, cell(now), 0), b = texelFetch(uPose, cell(now + 2), 0);
  vec4 q = texelFetch(uPose, cell(now + 1), 0), r = texelFetch(uPose, cell(now + 3), 0);
  vec3 offset = p - mix(texelFetch(uGuides, cell(rest), 0).xyz, texelFetch(uGuides, cell(rest + 1), 0).xyz, f);
  // A stretched curl gets narrower; the rest of the offset keeps its size.
  float curl = min(1.0, uCurlRadius / max(length(offset), 1e-6));
  offset *= 1.0 + (mix(a.w, b.w, f) - 1.0) * curl;
  q = normalize(mix(q, dot(q, r) < 0.0 ? -r : r, f));
  return mix(a.xyz, b.xyz, f) + turn(q, offset);
}

vec3 blended(vec3 p, vec4 link, float x) {
  vec3 out_ = carried(p, int(link.x), x);
  return link.z >= 1.0 ? out_ : mix(carried(p, int(link.y), x), out_, link.z);
}

void main() {
  int k = int(gl_FragCoord.y) * ${POINTS_WIDTH} + int(gl_FragCoord.x);
  int strand = k / uPer, i = k - strand * uPer;
  if (strand >= uCount) discard;
  vec3 p = texelFetch(uRest, cell(k), 0).xyz;
  vec3 from = texelFetch(uRest, cell(k - i), 0).xyz;
  vec3 root = texelFetch(uRoots, cell(strand * 3), 0).xyz;
  if (uAttach == 0) {
    vec3 d = p - from;
    vec3 x0 = texelFetch(uStrand, cell(strand * 3 + 1), 0).xyz, n0 = texelFetch(uStrand, cell(strand * 3 + 2), 0).xyz;
    vec3 x1 = texelFetch(uRoots, cell(strand * 3 + 1), 0).xyz, n1 = texelFetch(uRoots, cell(strand * 3 + 2), 0).xyz;
    p = root + x1 * dot(d, x0) + cross(n1, x1) * dot(d, cross(n0, x0)) + n1 * dot(d, n0);
  } else {
    vec4 link = texelFetch(uStrand, cell(strand * 3), 0);
    float u = float(i) / float(uPer - 1);
    p = blended(p, link, u * link.w * float(uGuidePer - 1));
    if (uAttach == 1 && u < 0.35) p += (root - blended(from, link, 0.0)) * (1.0 - smoothstep(0.0, 0.35, u));
  }
  outPoint = vec4(p, 1.0);
}
`;

/** Key light at every strand point: head shadow and hairs in front of it. */
export const lightFragment = /* glsl */ `
precision highp float;
precision highp int;
${lighting}
uniform highp sampler2D uPoints;
out vec4 outLight;
void main() {
  vec3 p = texelFetch(uPoints, ivec2(gl_FragCoord.xy), 0).xyz;
  float ahead = hairAhead(p, 5.0, 0.0004);
  outLight = vec4(headShadow(p, uLightDir[0], 7.0), sqrt(min(ahead / ${DEPTH.toFixed(1)}, 1.0)), 0.0, 1.0);
}
`;

/** Strands as camera-facing ribbons, at least about one pixel wide. */
const ribbon = /* glsl */ `
precision highp int;
uniform highp sampler2D uPoints;
uniform int uPer;
uniform float uPixel;
uniform float uThicken;
uniform float uTaper;
in float aWidth;
${fetch}
vec3 pointAt(int i) {
  return texelFetch(uPoints, cell(gl_InstanceID * uPer + clamp(i, 0, uPer - 1)), 0).xyz;
}

struct Fiber { vec3 at; vec3 along; float s; float share; float pixels; };

Fiber fiber() {
  int i = int(position.x);
  Fiber f;
  vec3 p = pointAt(i);
  f.along = normalize(pointAt(i + 1) - pointAt(i - 1) + vec3(1e-7));
  f.s = position.x / float(uPer - 1);
  bool parallel = projectionMatrix[3][3] == 1.0;
  vec3 v = parallel ? vec3(viewMatrix[0][2], viewMatrix[1][2], viewMatrix[2][2]) : normalize(cameraPosition - p);
  float pixel = uPixel * (parallel ? 1.0 : -(viewMatrix * vec4(p, 1.0)).z);
  // Much wider hairs would show their blunt ends along the hairline.
  float thicken = mix(min(uThicken, 1.6), uThicken, smoothstep(0.0, 0.15, f.s));
  float width = 0.5 * aWidth * thicken * max(1.0 - uTaper * f.s * f.s, 0.08);
  float drawn = max(width, pixel * 0.85);
  f.share = width / drawn;
  f.pixels = drawn / pixel;
  f.at = p + normalize(cross(f.along, v) + vec3(1e-7)) * position.y * drawn;
  return f;
}
`;

/**
 * Fiber scattering after Marschner et al. 2003: reflection (R), transmission
 * (TT) and internal reflection (TRT), with the azimuthal fits of Karis 2016.
 * Light that passed through other hairs follows the dual scattering
 * approximation of Zinke et al. 2008. Light sources widen every lobe by their
 * own size.
 */
const shading = /* glsl */ `
${lamps}
uniform vec3 uAbsorption;
uniform float uGray;
uniform float uVariation;
uniform float uRootShade;
uniform float uTipFade;
uniform float uRough;
uniform float uAzimuth;
uniform float uTilt;
uniform float uWet;
uniform float uCrossing;
uniform float uSparse;

const float PI = 3.14159265;

float gauss(float x, float variance) {
  return exp(-0.5 * x * x / variance) / sqrt(6.2831853 * variance);
}

/** Lobe around the fiber that peaks where c is 1, widened by a light. */
float ring(float c, float sharp, float peak, float wide) {
  float k = 1.0 / (1.0 / sharp + wide);
  float scale = sqrt(k / sharp) * (1.0 + 0.125 / sharp) / (1.0 + 0.125 / k);
  return peak * scale * exp(k * (c - 1.0));
}

float fresnel(float c) {
  return 0.0465 + 0.9535 * pow(1.0 - clamp(c, 0.0, 1.0), 5.0);
}

struct Medium {
  /** Share of light a hair passes on, forwards and backwards. */
  vec3 front;
  vec3 back;
  /** Light returned by the hairs behind. */
  vec3 depths;
};

Medium measure(vec3 absorb, float cosD) {
  Medium f;
  float graze = pow(1.0 - cosD, 5.0);
  vec3 through = exp(-1.85 * absorb / max(cosD, 0.35));
  f.front = mix(0.045 + 0.835 * through, vec3(0.5), graze);
  f.back = mix(0.05 + 0.055 * through * through, vec3(0.45), graze);
  vec3 ff = f.front * f.front;
  vec3 rest = 1.0 - ff;
  f.depths = min(f.back * ff / rest + f.back * f.back * f.back * ff / (rest * rest * rest), vec3(0.8));
  return f;
}

/**
 * Light leaving the hair towards the viewer for one light source. ahead is the
 * number of hairs the light has crossed.
 */
vec3 scatter(vec3 t, vec3 v, vec3 l, vec3 absorb, float ahead, float lambda, float rough, float around) {
  float sinL = clamp(dot(t, l), -1.0, 1.0), sinV = clamp(dot(t, v), -1.0, 1.0);
  float cosL = sqrt(1.0 - sinL * sinL);
  float cosD = cos(0.5 * abs(asin(sinV) - asin(sinL)));
  vec3 lp = l - t * sinL, vp = v - t * sinV;
  float cosPhi = dot(lp, vp) * inversesqrt(dot(lp, lp) * dot(vp, vp) + 1e-5);
  float halfPhi = sqrt(clamp(0.5 + 0.5 * cosPhi, 0.0, 1.0));

  Medium f = measure(absorb, cosD);
  float direct = exp(-ahead);
  vec3 passed = 0.8 * pow(f.front, vec3(ahead)) * (1.0 - direct);
  float spread = min(ahead, 6.0) * 0.045 * (1.0 - direct);
  float light = 1.0 / lambda + spread;
  float wide = light + around * around * 0.35 + 3.0 * spread;

  float sum = sinL + sinV;
  float base = rough * rough;
  float refraction = 1.19 / cosD + 0.36 * cosD;
  float sinT = clamp(max(abs(sinL), abs(sinV)) / 1.55, 0.0, 1.0);
  float path = 1.0 / sqrt(1.0 - sinT * sinT);

  float mR = gauss(sum + 2.0 * uTilt, base + light);
  float mTT = gauss(sum - uTilt, 0.35 * base + light);
  float mTRT = gauss(sum - 4.0 * uTilt, 2.5 * base + light);

  vec3 s = vec3(mR * 0.25 * halfPhi * fresnel(sqrt(clamp(0.5 + 0.5 * dot(v, l), 0.0, 1.0))) * (1.0 + 1.2 * uWet));

  float h = halfPhi * (1.0 + (0.6 - 0.8 * cosPhi) / refraction);
  float fT = 1.0 - fresnel(cosD * sqrt(clamp(1.0 - h * h, 0.0, 1.0)));
  s += mTT * fT * fT * exp(-2.0 * absorb * path * sqrt(clamp(1.0 - h * h / (refraction * refraction), 0.0, 1.0))) * ring(-cosPhi, 3.65, 0.72, wide);

  float fI = fresnel(cosD * 0.5);
  float inside = sqrt(1.0 - 0.75 / (refraction * refraction));
  s += mTRT * (1.0 - fI) * (1.0 - fI) * fI * exp(-4.0 * absorb * path * inside) * ring(cosPhi, 17.0, 1.25, wide);

  // Hairs behind this one send light back, spread along the fiber.
  vec3 returned = f.depths * gauss(sum - 0.6 * uTilt, 0.16 + light) * (0.44 * (1.0 - 0.45 * uWet)) * mix(1.0, 0.35, uSparse);
  return (direct + passed) * PI * cosL * (s + returned);
}

/** Light from one point of a hair, s of the way along it. key and cover count the hairs in front. */
vec3 hairLight(vec3 at, vec3 along, float s, vec2 key, vec4 cover, vec4 tint) {
  vec3 t = normalize(along);
  vec3 v = normalize(cameraPosition - at);

  // Pigment differs between hairs and along each of them.
  float pigment = exp(1.5 * uVariation * (tint.x - 0.5));
  pigment *= max(1.0 + uRootShade * (1.0 - 1.6 * s), 0.1) * (1.0 - 0.75 * uTipFade * s * s);
  vec3 absorb = tint.y < uGray ? vec3(0.012, 0.014, 0.020) * (0.6 + tint.x) : uAbsorption * pigment;

  float rough = mix(0.10 + 0.62 * uRough, 0.09, 0.75 * uWet) * (0.85 + 0.3 * tint.z);
  float around = mix(uAzimuth, 0.2, 0.6 * uWet);
  // Cuticle scales never line up perfectly.
  t = normalize(t + v * ((tint.z - 0.5) * 0.10));

  vec3 c = vec3(0.0);
  for (int i = 0; i < uLightCount; i++) {
    float ahead = i == 0 && uShadowTaps > 0 ? key.y : max(cover.x + dot(cover.yzw, uLightDir[i]), 0.0);
    float open = i == 0 && uShadowTaps > 0 ? key.x : 1.0;
    c += uLightColor[i] * open * scatter(t, v, uLightDir[i], absorb, ahead * uCrossing, uLightSharp[i], rough, around);
  }

  // The sky lights hair from everywhere that is not covered by more hair.
  Medium f = measure(absorb, 0.9);
  vec3 facing = normalize(v - t * dot(v, t) + 1e-5);
  vec3 up = normalize(facing + 0.7 * (uUp - t * dot(uUp, t)));
  float above = max(cover.x + 0.6 * dot(cover.yzw, up), 0.0) * uCrossing;
  float bare = exp(-0.8 * above);
  vec3 reach = bare + 0.8 * pow(f.front, vec3(above)) * (1.0 - bare);
  c += skyColor(up) * reach * (f.depths * (0.95 - 0.4 * uWet) * mix(1.0, 0.5, uSparse) + f.back * 0.55);
  c += skyColor(-facing) * f.front * f.front * 0.18 * exp(-max(cover.x + dot(cover.yzw, -facing), 0.0) * uCrossing);
  return c;
}
`;

/**
 * With QUICK, light is computed per strand point instead of per pixel. Many
 * hairs overlap in every pixel, so that is far less work while hair moves.
 */
export const hairVertex = /* glsl */ `
${ribbon}
uniform highp sampler2D uLit;
uniform sampler2D uAround;
in vec4 aTint;
out vec4 vStrand;
flat out vec4 vTint;
#ifdef QUICK
${shading}
out vec3 vColor;
#else
out vec3 vWorld;
out vec3 vAlong;
out vec2 vKey;
out vec4 vCover;
#endif
void main() {
  Fiber f = fiber();
  ivec2 k = cell(gl_InstanceID * uPer + int(position.x));
  vec2 lit = texelFetch(uLit, k, 0).rg;
  vec2 key = vec2(lit.r, lit.g * lit.g * ${DEPTH.toFixed(1)});
  vec4 around = texelFetch(uAround, k, 0);
  vec4 cover = vec4(around.x, around.yzw * 2.0 - 1.0 - 1.0 / 255.0) * ${DEPTH.toFixed(1)};
  vStrand = vec4(f.s, position.y, f.share, f.pixels);
  vTint = aTint;
#ifdef QUICK
  vColor = hairLight(f.at, f.along, f.s, key, cover, aTint);
#else
  vWorld = f.at;
  vAlong = f.along;
  vKey = key;
  vCover = cover;
#endif
  gl_Position = projectionMatrix * viewMatrix * vec4(f.at, 1.0);
}
`;

export const hairFragment = /* glsl */ `
precision highp float;
${pixel}
in vec4 vStrand;
flat in vec4 vTint;
#ifdef QUICK
in vec3 vColor;
#else
${shading}
in vec3 vWorld;
in vec3 vAlong;
in vec2 vKey;
in vec4 vCover;
#endif
out vec4 outColor;

void main() {
  // Thin hairs cover a pixel by chance, each with its own pattern. Covering
  // samples by alpha would put every thin hair on the same ones, and ten of
  // them would hide no more than one.
  if (fract(pixelNoise() + dot(vTint.xyz, vec3(157.59, 192.49, 145.31))) >= vStrand.z) discard;
#ifdef QUICK
  vec3 c = vColor;
#else
  vec3 c = hairLight(vWorld, vAlong, vStrand.x, vKey, vCover, vTint);
#endif
  // Hairs several pixels wide show that they are round.
  float round_ = sqrt(max(1.0 - vStrand.y * vStrand.y, 0.0));
  c *= mix(1.0, 0.45 + 0.72 * round_, smoothstep(1.6, 4.0, vStrand.w));
  outColor = vec4(present(c), 1.0);
}
`;

/** First hair seen from the light. */
export const frontVertex = /* glsl */ `
${ribbon}
out float vShare;
flat out float vSeed;
in vec4 aTint;
void main() {
  Fiber f = fiber();
  vShare = f.share;
  vSeed = aTint.z;
  gl_Position = projectionMatrix * viewMatrix * vec4(f.at, 1.0);
}
`;

export const frontFragment = /* glsl */ `
precision highp float;
in float vShare;
flat in float vSeed;
out vec4 outColor;
void main() {
  if (vShare < 0.15 + 0.5 * vSeed) discard;
  outColor = vec4(1.0);
}
`;

/** Adds each hair to its layer and to those behind. */
export const layersFragment = /* glsl */ `
precision highp float;
uniform highp sampler2D uFront;
uniform float uWeight;
in float vShare;
flat in float vSeed;
out vec4 outColor;
void main() {
  float behind = (gl_FragCoord.z - texelFetch(uFront, ivec2(gl_FragCoord.xy), 0).r) * ${SHADOW_DEPTH.toFixed(2)};
  outColor = vec4(lessThan(vec4(behind), vec4(0.003, 0.010, 0.028, 9.0))) * (vShare * uWeight);
}
`;

/** Guide curves, drawn over the hair while grooming. */
export const guideVertex = /* glsl */ `
precision highp int;
uniform highp sampler2D uPose;
uniform int uPoseOffset;
out float vFade;
${fetch}
void main() {
  vec3 p = texelFetch(uPose, cell(uPoseOffset + int(position.x) * 2), 0).xyz;
  vFade = position.y;
  gl_Position = projectionMatrix * viewMatrix * vec4(p, 1.0);
}
`;

export const guideFragment = /* glsl */ `
precision highp float;
in float vFade;
out vec4 outColor;
void main() {
  outColor = vec4(vec3(0.62, 0.40, 0.24), mix(0.35, 0.95, vFade));
}
`;
