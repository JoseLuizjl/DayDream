export const MAX_LIGHTS = 4;

/**
 * Lights are spherical Gaussian lobes, so softboxes of any size have closed
 * form diffuse and specular responses and no environment map is needed.
 * Irradiance fit: Stephen Hill, "SG Irradiance"; scattering by widening each
 * color channel's lobe: Matt Pettineo, "Approximating Subsurface Scattering
 * With Spherical Gaussians".
 */
export const lighting = /* glsl */ `
uniform int uLightCount;
uniform vec3 uLightDir[${MAX_LIGHTS}];
uniform vec3 uLightColor[${MAX_LIGHTS}];
uniform float uLightSharp[${MAX_LIGHTS}];
uniform vec3 uSky;
uniform vec3 uGround;
uniform float uExposure;
uniform highp sampler2D uShadowMap;
uniform mat4 uShadowMatrix;
uniform float uShadowTexel;
uniform int uShadowTaps;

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

vec3 skyColor(vec3 d) {
  return mix(uGround, uSky, smoothstep(-0.9, 0.9, d.y));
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

float keyShadow(vec3 world, vec3 n, float radius) {
  if (uShadowTaps == 0) return 1.0;
  vec4 q = uShadowMatrix * vec4(world + n * 0.0012, 1.0);
  vec3 s = q.xyz * 0.5 + 0.5;
  if (any(lessThan(s.xy, vec2(0.0))) || any(greaterThan(s.xy, vec2(1.0)))) return 1.0;
  float angle = 6.2831853 * fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
  mat2 spin = mat2(cos(angle), sin(angle), -sin(angle), cos(angle));
  float lit = 0.0;
  for (int i = 0; i < uShadowTaps; i++) {
    vec2 at = s.xy + spin * DISC[i] * uShadowTexel * radius;
    lit += step(s.z - 0.0016, texture(uShadowMap, at).r);
  }
  return lit / float(uShadowTaps);
}

/** Filmic curve that keeps highlights on skin from turning yellow. */
vec3 present(vec3 c) {
  c *= uExposure;
  vec3 x = c * 0.92;
  float peak = max(x.r, max(x.g, x.b));
  vec3 curve = (x * (2.35 * x + 0.10)) / (x * (2.18 * x + 0.62) + 0.13);
  float mapped = (peak * (2.35 * peak + 0.10)) / (peak * (2.18 * peak + 0.62) + 0.13);
  vec3 hue = x * (mapped / max(peak, 1e-4));
  c = clamp(mix(hue, curve, 0.62), 0.0, 1.0);
  return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}
`;
