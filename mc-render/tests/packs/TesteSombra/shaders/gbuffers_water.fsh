#version 120
uniform sampler2D texture;
uniform sampler2D lightmap;
uniform vec3 sunPosition;
varying vec2 texcoord;
varying vec2 lmcoord;
varying vec4 glcolor;
varying vec3 normal;
void main() {
    vec4 c = texture2D(texture, texcoord) * glcolor; c.rgb = mix(c.rgb, vec3(0.1, 0.3, 0.9), 0.4);
    c.rgb *= texture2D(lightmap, lmcoord).rgb;
    // Luz direcional do sol pela normal (prova que normal e sunPosition fecham).
    float sun = max(dot(normal, normalize(sunPosition)), 0.0);
    c.rgb *= 0.65 + 0.5 * sun;
/* DRAWBUFFERS:0 */
    gl_FragData[0] = c;
}
