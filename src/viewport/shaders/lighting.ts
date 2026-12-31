export const MAX_LIGHTS = 4;

/** Meters covered by the depth range of the key light's shadow camera. */
export const SHADOW_DEPTH = 1.55;

/** Lights and sky; also usable in vertex shaders. */
export const lamps = /* glsl */ `
uniform int uLightCount;
uniform vec3 uLightDir[${MAX_LIGHTS}];
uniform vec3 uLightColor[${MAX_LIGHTS}];
uniform float uLightSharp[${MAX_LIGHTS}];
uniform vec3 uSky;
uniform vec3 uGround;
uniform vec3 uUp;
uniform int uShadowTaps;

vec3 skyColor(vec3 d) {
  return mix(uGround, uSky, smoothstep(-0.9, 0.9, dot(d, uUp)));
}
`;

/** Noise and output of a fragment. */
export const pixel = /* glsl */ `
uniform float uExposure;
uniform float uNoise;

/** Interleaved gradient noise that changes with every accumulated image. */
float pixelNoise() {
  return fract(52.9829189 * fract(dot(gl_FragCoord.xy + uNoise * 5.588238, vec2(0.06711056, 0.00583715))));
}

/**
 * Exposed radiance squeezed into 0..1, so that averaging samples does not let
 * single bright ones win. The display pass undoes it before tone mapping.
 */
vec3 present(vec3 c) {
  c = max(c * uExposure, 0.0);
  return c / (1.0 + max(c.r, max(c.g, c.b)));
}
`;

/**
 * Lights are spherical Gaussian lobes, so softboxes of any size have closed
 * form diffuse and specular responses and no environment map is needed.
 * Irradiance fit: Stephen Hill, "SG Irradiance"; scattering by widening each
 * color channel's lobe: Matt Pettineo, "Approximating Subsurface Scattering
 * With Spherical Gaussians".
 *
 * Hair shadows are deep opacity maps (Yuksel and Keyser 2008): four layers
 * behind the first hair seen from the light count the hairs in between.
 */
export const lighting = /* glsl */ `
${lamps}
${pixel}
uniform highp sampler2D uShadowMap;
uniform highp sampler2D uHairFront;
uniform highp sampler2D uHairLayers;
uniform int uHairCasts;
uniform mat4 uShadowMatrix;
uniform float uShadowTexel;

float lobeIrradiance(float mu, float lambda) {
  float eml = exp(-lambda);
  float em2l = eml * eml;
  float rl = 1.0 / lambda;
  float scale = 1.0 + 2.0 * em2l - rl;
  float bias = (eml - em2l) * rl - em2l;
  float x = sqrt(max(1.0 - scale, 1e-5));
  float x0 = 0.36 * mu;
  float x1 = x / (4.0 * 0.36);
  float n = x0 + x1;
  float y = abs(x0) <= x1 ? n * n / x : clamp(mu, 0.0, 1.0);
  return max(scale * y + bias, 0.0);
}

float ggx(float nh, float a2) {
  float d = nh * nh * (a2 - 1.0) + 1.0;
  return a2 / (3.14159265 * d * d);
}

float specular(vec3 n, vec3 v, vec3 l, float rough, float lambda, float f0) {
  vec3 h = normalize(v + l);
  float nl = clamp(dot(n, l), 0.0, 1.0);
  float nv = clamp(abs(dot(n, v)), 1e-3, 1.0);
  float a = rough * rough;
  float a2 = a * a;
  float wide = clamp(a2 + 0.5 / lambda, 0.0, 1.0);
  float k = 0.5 * a + 0.0625;
  float vis = 0.25 / ((nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
  float f = f0 + (1.0 - f0) * pow(1.0 - clamp(dot(v, h), 0.0, 1.0), 5.0);
  return ggx(clamp(dot(n, h), 0.0, 1.0), wide) * vis * f * nl;
}

/** Split-sum approximation for the uniform part of the environment. */
float ambientSpecular(float nv, float rough, float f0) {
  vec4 r = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
  float a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
  vec2 ab = vec2(-1.04, 1.04) * a + r.zw;
  return f0 * ab.x + ab.y;
}

const vec2 DISC[16] = vec2[16](
  vec2(-0.942, -0.399), vec2(0.946, -0.769), vec2(-0.094, -0.929), vec2(0.345, 0.294),
  vec2(-0.916, 0.458), vec2(-0.815, -0.879), vec2(-0.383, 0.277), vec2(0.975, 0.756),
  vec2(0.443, -0.975), vec2(0.537, -0.474), vec2(-0.265, -0.419), vec2(0.792, 0.191),
  vec2(-0.242, 0.997), vec2(-0.814, 0.914), vec2(0.200, 0.786), vec2(0.144, -0.141));

mat2 discSpin() {
  float angle = 6.2831853 * pixelNoise();
  return mat2(cos(angle), sin(angle), -sin(angle), cos(angle));
}

/** Share of the key light that the head lets through. */
float headShadow(vec3 world, vec3 n, float radius) {
  if (uShadowTaps == 0) return 1.0;
  vec3 s = (uShadowMatrix * vec4(world + n * 0.0012, 1.0)).xyz * 0.5 + 0.5;
  if (any(lessThan(s.xy, vec2(0.0))) || any(greaterThan(s.xy, vec2(1.0)))) return 1.0;
  mat2 spin = discSpin();
  float lit = 0.0;
  for (int i = 0; i < uShadowTaps; i++) {
    vec2 at = s.xy + spin * DISC[i] * uShadowTexel * radius;
    lit += step(s.z - 0.0016, textureLod(uShadowMap, at, 0.0).r);
  }
  return lit / float(uShadowTaps);
}

/** Drawn hairs between a point and the key light. */
float hairAhead(vec3 world, float radius, float bias) {
  if (uHairCasts == 0) return 0.0;
  vec3 s = (uShadowMatrix * vec4(world, 1.0)).xyz * 0.5 + 0.5;
  if (any(lessThan(s.xy, vec2(0.0))) || any(greaterThan(s.xy, vec2(1.0)))) return 0.0;
  mat2 spin = discSpin();
  int taps = max(uShadowTaps / 2, 3);
  float total = 0.0;
  for (int i = 0; i < taps; i++) {
    vec2 at = s.xy + spin * DISC[i] * uShadowTexel * radius;
    float behind = (s.z - textureLod(uHairFront, at, 0.0).r) * ${SHADOW_DEPTH.toFixed(2)} - bias;
    if (behind <= 0.0) continue;
    vec4 layer = textureLod(uHairLayers, at, 0.0);
    total += behind < 0.003 ? layer.x * behind / 0.003
      : behind < 0.010 ? mix(layer.x, layer.y, (behind - 0.003) / 0.007)
      : behind < 0.028 ? mix(layer.y, layer.z, (behind - 0.010) / 0.018)
      : mix(layer.z, layer.w, clamp((behind - 0.028) / 0.050, 0.0, 1.0));
  }
  return total / float(taps);
}

/** Key light on anything but hair: shaded by the head and by hair. */
float keyShadow(vec3 world, vec3 n, float radius) {
  if (uShadowTaps == 0) return 1.0;
  return headShadow(world, n, radius) * exp(-1.1 * hairAhead(world, radius * 0.8, 0.0006));
}
`;
