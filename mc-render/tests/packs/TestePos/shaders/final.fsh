#version 120
uniform sampler2D gcolor;
uniform float frameTimeCounter;
varying vec2 texcoord;
void main() {
    vec3 c = texture2D(gcolor, texcoord).rgb;
    float l = dot(c, vec3(0.299, 0.587, 0.114));
    c = mix(vec3(l), c, 1.35);
    vec2 v = texcoord - 0.5;
    c *= 1.0 - dot(v, v) * 0.9;
    gl_FragColor = vec4(c, 1.0);
}
