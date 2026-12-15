#version 120
uniform mat4 gbufferModelViewInverse;
uniform mat4 shadowModelView;
uniform mat4 shadowProjection;
varying vec2 texcoord;
varying vec2 lmcoord;
varying vec4 glcolor;
varying vec3 shadowPos;
void main() {
    gl_Position = ftransform();
    texcoord = gl_MultiTexCoord0.xy;
    lmcoord = (gl_TextureMatrix[1] * gl_MultiTexCoord1).xy;
    glcolor = gl_Color;
    vec4 playerPos = gbufferModelViewInverse * (gl_ModelViewMatrix * gl_Vertex);
    vec4 sp = shadowProjection * (shadowModelView * playerPos);
    shadowPos = sp.xyz * 0.5 + 0.5;
}
