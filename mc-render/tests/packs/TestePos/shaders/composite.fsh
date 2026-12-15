#version 120
/* DRAWBUFFERS:0 */
uniform sampler2D gcolor;
uniform sampler2D depthtex0;
uniform mat4 gbufferProjectionInverse;
uniform float viewWidth;
uniform float viewHeight;
uniform float far;
varying vec2 texcoord;

float viewDist(vec2 uv) {
    float d = texture2D(depthtex0, uv).r;
    vec4 p = gbufferProjectionInverse * vec4(vec3(uv, d) * 2.0 - 1.0, 1.0);
    return length(p.xyz / p.w);
}

void main() {
    vec3 c = texture2D(gcolor, texcoord).rgb;
    vec2 px = vec2(1.0 / viewWidth, 1.0 / viewHeight);
    float d = viewDist(texcoord);
    float e = abs(viewDist(texcoord + vec2(px.x, 0.0)) - d) + abs(viewDist(texcoord + vec2(0.0, px.y)) - d);
    // Contorno onde a distância salta (bordas de blocos e entidades).
    float edge = smoothstep(0.08 * d, 0.2 * d, e) * step(texture2D(depthtex0, texcoord).r, 0.9999);
    c = mix(c, vec3(0.0), edge * 0.85);
    // Neblina azulada pela distância reconstruída.
    float fog = clamp(d / far, 0.0, 1.0);
    c = mix(c, vec3(0.55, 0.7, 1.0), fog * fog * 0.6);
    gl_FragData[0] = vec4(c, 1.0);
}
