#version 120
uniform sampler2D texture;
uniform sampler2D lightmap;
uniform sampler2DShadow shadowtex0;
varying vec2 texcoord;
varying vec2 lmcoord;
varying vec4 glcolor;
varying vec3 shadowPos;
void main() {
    vec4 c = texture2D(texture, texcoord) * glcolor;
    c.rgb *= texture2D(lightmap, lmcoord).rgb;
    float s = shadow2D(shadowtex0, vec3(shadowPos.xy, shadowPos.z - 0.002)).r;
    c.rgb *= mix(0.45, 1.0, s);
/* DRAWBUFFERS:0 */
    gl_FragData[0] = c;
}
