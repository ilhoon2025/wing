#version 330 core
// rust-glass 0.5.1 (https://github.com/MasterKPG/rust-glass, MIT, LICENSE-MIT)의 glass.wgsl을 naga 31.0.1로 바꾼 것.
struct Globals {
    vec2 size;
    vec2 tex_size;
    vec2 light;
    float time;
    float ppp;
    float quality;
    float height;
    vec2 offset;
};
struct Glass {
    vec4 bounds;
    vec4 clip;
    vec4 tint;
    uint shape_start;
    uint shape_count;
    uint mask;
    float fuse;
    float inner_amount;
    float inner_height;
    float outer_amount;
    float outer_height;
    float dispersion;
    float blur;
    float magnify;
    float opacity;
    float face_lo;
    float face_hi;
    float saturation;
    float light_bend;
    float rim;
    float rim_width;
    float dark_edge;
    float light_spill;
    float inner_glow;
    float inner_shadow;
    float brightness;
    float rim_base;
    float pinch;
    float pinch_width;
    vec2 origin;
    float shadow;
    float shadow_radius;
    float shadow_y;
    float shadow_tint;
    vec2 glow_pos;
    float glow;
    float glow_radius;
    float edge_sides;
    float face_slope;
    float across;
    float shadow_hollow;
    vec4 interior;
    float haze;
    float haze_radius;
    vec2 pad;
};
struct GShape {
    vec2 center;
    vec2 half_;
    vec2 radius;
    float power;
    uint corners;
    vec4 tint;
    float fuse;
    float refraction;
    float shadow;
    float brightness;
    vec2 glow_pos;
    float glow;
    float pad;
};
struct Field {
    float d;
    vec2 n;
    vec4 tint;
    float half_;
    float slope;
    float refraction;
    float shadow;
    float brightness;
    vec3 glow;
};
const float HAZE_STEP = 0.6;
const float HAZE_BLUR = 0.8;

layout(std140) uniform Globals_block_0Fragment { Globals _group_0_binding_0_fs; };

layout(std140) uniform type_7_block_1Fragment { Glass _group_0_binding_3_fs[1]; };

layout(std140) uniform type_8_block_2Fragment { GShape _group_0_binding_4_fs[2]; };

uniform sampler2D _group_0_binding_5_fs;

layout(location = 0) out vec4 _fs2p_location0;

float corner_share(vec2 p, uint corners) {
    return 1.0;
}

vec3 sd_squircle(vec2 p_1, vec2 half_, vec2 r_in, float n, uint corners_1) {
    bool local = false;
    float _e5 = corner_share(p_1, corners_1);
    vec2 r_3 = max(min((r_in * _e5), half_), vec2(0.001));
    vec2 s_1 = mix(vec2(-1.0), vec2(1.0), greaterThanEqual(p_1, vec2(0.0)));
    vec2 q = (abs(p_1) - (half_ - r_3));
    if ((q.x > 0.0)) {
        local = (q.y > 0.0);
    } else {
        local = false;
    }
    bool _e31 = local;
    if (_e31) {
        vec2 u = (q / r_3);
        float l_2 = pow((pow(u.x, n) + pow(u.y, n)), (1.0 / n));
        float k_3 = pow(l_2, (1.0 - n));
        vec2 g_4 = ((vec2(pow(u.x, (n - 1.0)), pow(u.y, (n - 1.0))) * k_3) / r_3);
        float gl = max(length(g_4), 1e-5);
        return vec3(((l_2 - 1.0) / gl), ((s_1 * g_4) / vec2(gl)));
    }
    vec2 e = (q - r_3);
    if ((e.x > e.y)) {
        return vec3(e.x, s_1.x, 0.0);
    }
    return vec3(e.y, 0.0, s_1.y);
}

float edge_aa(float d) {
    return smoothstep(0.72, -0.72, d);
}

float luma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

float union_k(float k, vec2 na, vec2 nb) {
    return max((k * clamp((0.5 - (0.5 * dot(na, nb))), 0.0, 1.0)), 0.001);
}

Field field(uint start, uint count, float k_1, vec2 p_2) {
    Field f = Field(0.0, vec2(0.0), vec4(0.0), 0.0, 0.0, 0.0, 0.0, 0.0, vec3(0.0));
    float share = 0.0;
    uint i = 1u;
    GShape s0_ = _group_0_binding_4_fs[start];
    vec3 _e13 = sd_squircle((p_2 - s0_.center), s0_.half_, s0_.radius, s0_.power, s0_.corners);
    f.d = _e13.x;
    f.n = _e13.yz;
    f.tint = s0_.tint;
    f.half_ = min(s0_.half_.x, s0_.half_.y);
    f.refraction = s0_.refraction;
    f.shadow = s0_.shadow;
    f.brightness = s0_.brightness;
    f.glow = vec3(s0_.glow_pos, s0_.glow);
    share = s0_.fuse;
    bool loop_init = true;
    while(true) {
        if (!loop_init) {
            uint _e130 = i;
            i = (_e130 + 1u);
        }
        loop_init = false;
        uint _e41 = i;
        if ((_e41 < count)) {
        } else {
            break;
        }
        {
            uint _e44 = i;
            GShape s_2 = _group_0_binding_4_fs[(start + _e44)];
            vec3 _e54 = sd_squircle((p_2 - s_2.center), s_2.half_, s_2.radius, s_2.power, s_2.corners);
            float _e55 = share;
            vec2 _e60 = f.n;
            float _e62 = union_k((k_1 * min(_e55, s_2.fuse)), _e60, _e54.yz);
            float _e65 = f.d;
            float t_1 = clamp((0.5 + ((0.5 * (_e54.x - _e65)) / _e62)), 0.0, 1.0);
            vec2 _e78 = f.n;
            f.n = mix(_e54.yz, _e78, t_1);
            vec4 _e83 = f.tint;
            f.tint = mix(s_2.tint, _e83, t_1);
            float _e92 = f.half_;
            f.half_ = mix(min(s_2.half_.x, s_2.half_.y), _e92, t_1);
            float _e97 = f.refraction;
            f.refraction = mix(s_2.refraction, _e97, t_1);
            float _e102 = f.shadow;
            f.shadow = mix(s_2.shadow, _e102, t_1);
            float _e107 = f.brightness;
            f.brightness = mix(s_2.brightness, _e107, t_1);
            vec3 _e114 = f.glow;
            f.glow = mix(vec3(s_2.glow_pos, s_2.glow), _e114, t_1);
            float _e117 = share;
            share = mix(s_2.fuse, _e117, t_1);
            float _e122 = f.d;
            f.d = (mix(_e54.x, _e122, t_1) - ((_e62 * t_1) * (1.0 - t_1)));
        }
    }
    f.slope = 1.0;
    if ((count > 1u)) {
        vec2 _e138 = f.n;
        f.slope = min(length(_e138), 1.0);
    }
    vec2 _e144 = f.n;
    vec2 _e146 = f.n;
    f.n = (_e144 / vec2(max(length(_e146), 0.0001)));
    Field _e152 = f;
    return _e152;
}

float field_d(uint start_1, uint count_1, float k_2, vec2 p_3) {
    float d_1 = 0.0;
    vec2 n_1 = vec2(0.0);
    float share_1 = 0.0;
    uint i_1 = 1u;
    GShape s0_1 = _group_0_binding_4_fs[start_1];
    vec3 _e13 = sd_squircle((p_3 - s0_1.center), s0_1.half_, s0_1.radius, s0_1.power, s0_1.corners);
    d_1 = _e13.x;
    n_1 = _e13.yz;
    share_1 = s0_1.fuse;
    bool loop_init_1 = true;
    while(true) {
        if (!loop_init_1) {
            uint _e69 = i_1;
            i_1 = (_e69 + 1u);
        }
        loop_init_1 = false;
        uint _e22 = i_1;
        if ((_e22 < count_1)) {
        } else {
            break;
        }
        {
            uint _e25 = i_1;
            GShape s_3 = _group_0_binding_4_fs[(start_1 + _e25)];
            vec3 _e35 = sd_squircle((p_3 - s_3.center), s_3.half_, s_3.radius, s_3.power, s_3.corners);
            float _e36 = share_1;
            vec2 _e40 = n_1;
            float _e42 = union_k((k_2 * min(_e36, s_3.fuse)), _e40, _e35.yz);
            float _e44 = d_1;
            float t_2 = clamp((0.5 + ((0.5 * (_e35.x - _e44)) / _e42)), 0.0, 1.0);
            vec2 _e55 = n_1;
            n_1 = mix(_e35.yz, _e55, t_2);
            float _e58 = share_1;
            share_1 = mix(s_3.fuse, _e58, t_2);
            float _e61 = d_1;
            d_1 = (mix(_e35.x, _e61, t_2) - ((_e42 * t_2) * (1.0 - t_2)));
        }
    }
    float _e71 = d_1;
    return _e71;
}

float bevel(float t) {
    float u_1 = (1.0 - clamp(t, 0.0, 1.0));
    return (1.0 - sqrt(max((1.0 - (u_1 * u_1)), 0.0)));
}

float lens(Glass g, float inner, float depth, float side, float w) {
    float d_2 = 0.0;
    float wide = clamp((1.0 + (1.5 * w)), 0.4, 3.0);
    float _e17 = bevel((depth / max(g.outer_height, 0.5)));
    float _e29 = bevel((depth / max((g.inner_height * wide), 0.5)));
    d_2 = ((g.outer_amount * _e17) - ((inner * mix(1.0, side, g.tint.x)) * _e29));
    if ((g.pinch > 0.0)) {
        float t_3 = clamp((depth / max(g.pinch_width, 1.0)), 0.0, 1.0);
        float h = sin((3.1415927 * t_3));
        float _e46 = d_2;
        d_2 = (_e46 + ((((g.pinch * (1.0 + (0.3 * w))) * mix(1.0, (1.0 - side), g.tint.x)) * h) * ((t_3 < 0.5) ? 1.0 : h)));
    }
    float _e67 = d_2;
    return _e67;
}

float gauss(float x) {
    return exp((-(x) * x));
}

vec3 bicubic(vec2 uv, float lod) {
    vec2 dim = vec2(uvec2(textureSize(_group_0_binding_5_fs, int(lod)).xy));
    vec2 x_1 = ((uv * dim) - vec2(0.5));
    vec2 f_1 = fract(x_1);
    vec2 i_3 = floor(x_1);
    vec2 w0_ = ((((vec2(1.0) - f_1) * (vec2(1.0) - f_1)) * (vec2(1.0) - f_1)) / vec2(6.0));
    vec2 w1_ = (((vec2(4.0) - ((6.0 * f_1) * f_1)) + (((3.0 * f_1) * f_1) * f_1)) / vec2(6.0));
    vec2 w3_ = (((f_1 * f_1) * f_1) / vec2(6.0));
    vec2 w2_ = (((vec2(1.0) - w0_) - w1_) - w3_);
    vec2 g0_ = (w0_ + w1_);
    vec2 g1_ = (w2_ + w3_);
    vec2 h0_ = (((i_3 - vec2(0.5)) + (w1_ / g0_)) / dim);
    vec2 h1_ = (((i_3 + vec2(1.5)) + (w3_ / g1_)) / dim);
    vec4 _e69 = textureLod(_group_0_binding_5_fs, vec2(vec2(h0_.x, h0_.y)), lod);
    vec3 a = _e69.xyz;
    vec4 _e76 = textureLod(_group_0_binding_5_fs, vec2(vec2(h1_.x, h0_.y)), lod);
    vec3 b = _e76.xyz;
    vec4 _e83 = textureLod(_group_0_binding_5_fs, vec2(vec2(h0_.x, h1_.y)), lod);
    vec3 c_3 = _e83.xyz;
    vec4 _e90 = textureLod(_group_0_binding_5_fs, vec2(vec2(h1_.x, h1_.y)), lod);
    vec3 d_3 = _e90.xyz;
    return mix(mix(d_3, c_3, g0_.x), mix(b, a, g0_.x), g0_.y);
}

vec3 sample_bg(vec2 p_4, float r) {
    vec3 first = vec3(0.0);
    vec2 _e6 = _group_0_binding_0_fs.size;
    vec2 q_1 = clamp(p_4, vec2(0.5), (_e6 - vec2(0.5)));
    vec2 _e13 = _group_0_binding_0_fs.tex_size;
    vec2 uv_1 = (q_1 / _e13);
    if ((r < 0.35)) {
        vec4 _e20 = textureLod(_group_0_binding_5_fs, vec2(uv_1), 0.0);
        return _e20.xyz;
    }
    float lod_1 = clamp(log2((1.0 + (r * 0.75))), 0.0, 5.0);
    float _e32 = _group_0_binding_0_fs.quality;
    if ((_e32 > 1.5)) {
        vec4 _e37 = textureLod(_group_0_binding_5_fs, vec2(uv_1), lod_1);
        return _e37.xyz;
    }
    float l0_ = floor(lod_1);
    vec3 _e40 = bicubic(uv_1, l0_);
    if (((lod_1 - l0_) < 0.02)) {
        return _e40;
    }
    first = _e40;
    if ((l0_ < 0.5)) {
        vec4 _e50 = textureLod(_group_0_binding_5_fs, vec2(uv_1), 0.0);
        first = _e50.xyz;
    }
    vec3 _e52 = first;
    vec3 _e57 = bicubic(uv_1, min((l0_ + 1.0), 5.0));
    return mix(_e52, _e57, (lod_1 - l0_));
}

vec3 sample_wide(vec2 p_5, float r_1) {
    vec2 _e6 = _group_0_binding_0_fs.size;
    vec2 q_2 = clamp(p_5, vec2(0.5), (_e6 - vec2(0.5)));
    float lod_2 = clamp(roundEven(log2((1.0 + (r_1 * 0.75)))), 0.0, 5.0);
    float _e22 = _group_0_binding_0_fs.quality;
    if ((_e22 > 1.5)) {
        vec2 _e29 = _group_0_binding_0_fs.tex_size;
        vec4 _e31 = textureLod(_group_0_binding_5_fs, vec2((q_2 / _e29)), lod_2);
        return _e31.xyz;
    }
    vec2 _e35 = _group_0_binding_0_fs.tex_size;
    vec3 _e37 = bicubic((q_2 / _e35), lod_2);
    return _e37;
}

vec3 sample_haze(vec2 p_6, float r_2) {
    float e_1 = (r_2 * HAZE_STEP);
    vec3 _e9 = sample_wide((p_6 + vec2(e_1, 0.0)), (r_2 * HAZE_BLUR));
    vec3 _e15 = sample_wide((p_6 - vec2(e_1, 0.0)), (r_2 * HAZE_BLUR));
    vec3 _e22 = sample_wide((p_6 + vec2(0.0, e_1)), (r_2 * HAZE_BLUR));
    vec3 _e29 = sample_wide((p_6 - vec2(0.0, e_1)), (r_2 * HAZE_BLUR));
    return (0.25 * (((_e9 + _e15) + _e22) + _e29));
}

float tone(float l, float lo, float hi, float slope) {
    float range = max((hi - lo), 0.001);
    if ((slope < range)) {
        return ((lo + (slope * l)) + (((range - slope) * l) * l));
    }
    float r_4 = (slope / range);
    return (lo + ((slope * l) / pow((1.0 + ((((((r_4 * r_4) * r_4) - 1.0) * l) * l) * l)), 0.33333334)));
}

vec3 colored(float l_1, vec3 chroma) {
    return clamp((vec3(l_1) + chroma), vec3(0.0), vec3(1.0));
}

vec3 vibrance(vec3 c_1, float s) {
    float _e2 = luma(c_1);
    return max(mix(vec3(_e2), c_1, s), vec3(0.0));
}

float hollow_shadow(Glass g_1, float ds) {
    float x_2 = ((ds + (0.2 * g_1.shadow_radius)) / max((0.44 * g_1.shadow_radius), 1.0));
    return (exp(((-0.5 * x_2) * x_2)) * (1.0 + (0.6 * g_1.tint.z)));
}

float inner_ring(Glass g_2, vec2 p_7) {
    float _e7 = _group_0_binding_0_fs.ppp;
    float _e13 = field_d(g_2.shape_start, g_2.shape_count, g_2.fuse, (p_7 - vec2(0.0, (7.2 * _e7))));
    float _e16 = _group_0_binding_0_fs.ppp;
    float x_3 = (((_e13 / _e16) + 3.0) / 5.2);
    return exp(((-0.5 * x_3) * x_3));
}

vec4 shade(Glass g_3, vec2 p_8) {
    vec4 under = vec4(0.0);
    float ring = 0.0;
    bool local_1 = false;
    bool local_2 = false;
    vec3 rgb = vec3(0.0);
    bool local_3 = false;
    bool local_4 = false;
    bool local_5 = false;
    bool local_6 = false;
    vec4 out_ = vec4(0.0);
    float strip = 0.0;
    float blur = 0.0;
    vec3 c_2 = vec3(0.0);
    bool local_7 = false;
    bool local_8 = false;
    bool local_9 = false;
    vec3 sum = vec3(0.0);
    vec3 wsum = vec3(0.0);
    int steps = 0;
    bool local_10 = false;
    int i_2 = 0;
    bool local_11 = false;
    bool local_12 = false;
    float shaded = 0.0;
    bool local_13 = false;
    Field _e5 = field(g_3.shape_start, g_3.shape_count, g_3.fuse, p_8);
    float inner_1 = (g_3.inner_amount * _e5.refraction);
    float shadow = (g_3.shadow * _e5.shadow);
    float d_4 = _e5.d;
    vec2 n_2 = _e5.n;
    float _e14 = edge_aa(d_4);
    if (!((_e14 < 1.0))) {
        local_1 = (g_3.shadow_hollow > 0.0);
    } else {
        local_1 = true;
    }
    bool _e29 = local_1;
    if (_e29) {
        local_2 = (shadow > 0.001);
    } else {
        local_2 = false;
    }
    bool _e35 = local_2;
    if (_e35) {
        float _e43 = field_d(g_3.shape_start, g_3.shape_count, g_3.fuse, (p_8 - vec2(0.0, g_3.shadow_y)));
        float _e44 = hollow_shadow(g_3, _e43);
        ring = (_e44 * g_3.shadow_hollow);
        float full = (1.0 / (1.0 + exp((_e43 / (g_3.shadow_radius * 0.38)))));
        float _e60 = ring;
        float soft = ((full * (1.0 - g_3.shadow_hollow)) + _e60);
        float _e67 = _group_0_binding_0_fs.ppp;
        float contact = ((((exp((-(max(d_4, 0.0)) / (1.2 * _e67))) * min(g_3.dark_edge, 0.3)) * 0.3) * (1.0 - g_3.shadow_hollow)) * (1.0 - g_3.edge_sides));
        float a_1 = clamp(((shadow * soft) + (contact * g_3.opacity)), 0.0, 1.0);
        if ((g_3.shadow_tint > 0.0)) {
            local_3 = (a_1 > 0.004);
        } else {
            local_3 = false;
        }
        bool _e104 = local_3;
        if (_e104) {
            float _e109 = _group_0_binding_0_fs.quality;
            local_4 = (_e109 < 1.5);
        } else {
            local_4 = false;
        }
        bool _e113 = local_4;
        if (_e113) {
            vec2 q_3 = (p_8 - (n_2 * (max(d_4, 0.0) + (_e5.half_ * 0.95))));
            float _e127 = _group_0_binding_0_fs.ppp;
            float spread_px = max((_e5.half_ * 1.6), (10.0 * _e127));
            vec3 _e134 = sample_wide(mix(q_3, g_3.origin, 0.55), spread_px);
            vec3 _e136 = vibrance(_e134, 2.4);
            rgb = (min(((_e136 * _e136) * 1.05), vec3(1.0)) * g_3.shadow_tint);
        }
        vec3 _e145 = rgb;
        under = vec4((_e145 * a_1), a_1);
    }
    if ((_e14 < 1.0)) {
        local_5 = (g_3.edge_sides > 0.0);
    } else {
        local_5 = false;
    }
    bool _e156 = local_5;
    if (_e156) {
        local_6 = (g_3.dark_edge > 0.0);
    } else {
        local_6 = false;
    }
    bool _e163 = local_6;
    if (_e163) {
        float _e168 = _group_0_binding_0_fs.ppp;
        float line = exp(-(pow((max(d_4, 0.0) / max((0.55 * _e168), 1.0)), 2.6)));
        float sides = mix((0.35 * (1.0 - g_3.tint.z)), 1.0, (n_2.x * n_2.x));
        float amount = (((((g_3.dark_edge * mix(0.5, 0.19, g_3.tint.z)) * sides) * line) * g_3.opacity) * g_3.edge_sides);
        if ((amount > 0.002)) {
            float _e208 = _group_0_binding_0_fs.ppp;
            vec3 _e215 = sample_bg((p_8 - (n_2 * (max(d_4, 0.0) + (2.0 * _e208)))), 2.0);
            float _e216 = luma(_e215);
            float k_4 = min((amount / max(_e216, 0.02)), 0.95);
            vec4 _e222 = under;
            float _e228 = under.w;
            under = vec4((_e222.xyz * (1.0 - k_4)), (1.0 - ((1.0 - _e228) * (1.0 - k_4))));
        }
    }
    vec4 _e237 = under;
    out_ = _e237;
    if ((_e14 > 0.0)) {
        float sd = (-(d_4) / max(_e5.slope, 0.02));
        float depth_1 = max(sd, 0.0);
        float op = g_3.opacity;
        float cb = cos(g_3.light_bend);
        float sb = sin(g_3.light_bend);
        float _e256 = _group_0_binding_0_fs.light.x;
        float _e261 = _group_0_binding_0_fs.light.y;
        float _e267 = _group_0_binding_0_fs.light.x;
        float _e272 = _group_0_binding_0_fs.light.y;
        vec2 light = vec2(((_e256 * cb) - (_e261 * sb)), ((_e267 * sb) + (_e272 * cb)));
        float facing = dot(n_2, light);
        float near = max(facing, 0.0);
        float far = max(-(facing), 0.0);
        float even = mix(1.0, -0.55, smoothstep(0.0, 0.5, far));
        float dispersion = (((g_3.dispersion * even) * (1.0 - g_3.tint.y)) * (1.0 - g_3.across));
        float corner = ((((g_3.dispersion * 2.0) * n_2.x) * n_2.y) * g_3.tint.y);
        vec2 base = (g_3.origin + ((p_8 - g_3.origin) / vec2(max(g_3.magnify, 0.05))));
        float side_1 = (((n_2.x * n_2.x) * n_2.x) * n_2.x);
        float _e326 = lens(g_3, inner_1, depth_1, side_1, 0.0);
        if ((g_3.pinch > 0.0)) {
            strip = (mix(1.0, (1.0 - side_1), g_3.tint.x) * (1.0 - smoothstep(0.5, 0.8, (depth_1 / max(g_3.pinch_width, 1.0)))));
        }
        float _e350 = strip;
        float turn = max(abs(_e326), (g_3.pinch * _e350));
        vec2 across = (((vec2(-(n_2.y), n_2.x) * g_3.dispersion) * g_3.across) * turn);
        float apart = (abs(across.x) + abs(across.y));
        float _e370 = lens(g_3, inner_1, (depth_1 + 0.5), side_1, 0.0);
        float _e378 = lens(g_3, inner_1, max((depth_1 - 0.5), 0.0), side_1, 0.0);
        float foot = abs(((1.0 - _e370) + _e378));
        blur = (g_3.blur * mix(0.45, 1.0, smoothstep(0.0, max(g_3.inner_height, 1.0), depth_1)));
        float spread = ((abs((_e326 * dispersion)) + apart) + ((abs(corner) * 4.0) * step(depth_1, max(g_3.pinch_width, g_3.inner_height))));
        float _e405 = blur;
        if ((_e405 < 3.0)) {
            if (!((spread > 0.35))) {
                local_8 = (foot > 1.3);
            } else {
                local_8 = true;
            }
            bool _e418 = local_8;
            local_7 = _e418;
        } else {
            local_7 = false;
        }
        bool _e420 = local_7;
        if (_e420) {
            float _e425 = _group_0_binding_0_fs.quality;
            local_9 = (_e425 < 1.5);
        } else {
            local_9 = false;
        }
        bool _e429 = local_9;
        if (_e429) {
            float _e436 = blur;
            float _e437 = blur;
            float rr = max(((_e437 < 1.2) ? 0.0 : _e436), min((foot * 0.09), 2.0));
            steps = ((abs(corner) > 0.1) ? 16 : 8);
            float _e456 = _group_0_binding_0_fs.quality;
            int most = ((_e456 > 0.5) ? 16 : 64);
            float wide_1 = ((abs((_e326 * dispersion)) + apart) * 1.34);
            while(true) {
                int _e467 = steps;
                if ((float(_e467) < wide_1)) {
                    int _e472 = steps;
                    local_10 = (_e472 < most);
                } else {
                    local_10 = false;
                }
                bool _e475 = local_10;
                if (_e475) {
                } else {
                    break;
                }
                {
                    int _e476 = steps;
                    steps = (_e476 * 2);
                }
            }
            bool loop_init_2 = true;
            while(true) {
                if (!loop_init_2) {
                    int _e551 = i_2;
                    i_2 = (_e551 + 1);
                }
                loop_init_2 = false;
                int _e481 = i_2;
                int _e482 = steps;
                if ((_e481 < _e482)) {
                } else {
                    break;
                }
                {
                    int _e484 = i_2;
                    int _e488 = steps;
                    float t_4 = ((float(_e484) + 0.5) / float(_e488));
                    int _e491 = i_2;
                    int _e495 = ((_e491 * 5) + 2);
                    int _e496 = steps;
                    int _e501 = steps;
                    float sub = (((float((_e495 - _e496 * (_e495 / _e496))) + 0.5) / float(_e501)) - 0.5);
                    vec3 hues = max((vec3(1.0) - (abs((vec3(t_4) - vec3(0.0, 0.5, 1.0))) * 1.9)), vec3(0.0));
                    vec3 w_1 = ((spread > 0.01) ? hues : vec3(1.0));
                    float hue = (1.0 - (2.0 * t_4));
                    float _e534 = lens(g_3, inner_1, max((depth_1 + sub), 0.0), side_1, (corner * hue));
                    float k_5 = ((_e534 * (1.0 + (dispersion * hue))) - sub);
                    vec3 _e540 = sum;
                    vec3 _e545 = sample_bg(((base + (n_2 * k_5)) + (across * hue)), rr);
                    sum = (_e540 + (_e545 * w_1));
                    vec3 _e548 = wsum;
                    wsum = (_e548 + w_1);
                }
            }
            vec3 _e553 = sum;
            vec3 _e554 = wsum;
            c_2 = (_e553 / _e554);
        } else {
            float _e556 = blur;
            blur = max(_e556, min(((foot - 1.0) * 0.4), 6.0));
            if ((spread > 0.35)) {
                float _e570 = _group_0_binding_0_fs.quality;
                local_11 = (_e570 < 1.5);
            } else {
                local_11 = false;
            }
            bool _e574 = local_11;
            if (_e574) {
                float _e582 = blur;
                vec3 _e583 = sample_bg(((base + ((n_2 * _e326) * (1.0 + dispersion))) + across), _e582);
                c_2.x = _e583.x;
                float _e588 = blur;
                vec3 _e589 = sample_bg((base + (n_2 * _e326)), _e588);
                c_2.y = _e589.y;
                float _e598 = blur;
                vec3 _e599 = sample_bg(((base + ((n_2 * _e326) * (1.0 - dispersion))) - across), _e598);
                c_2.z = _e599.z;
            } else {
                float _e603 = blur;
                vec3 _e604 = sample_bg((base + (n_2 * _e326)), _e603);
                c_2 = _e604;
            }
        }
        if ((g_3.haze > 0.0)) {
            vec3 _e608 = c_2;
            vec3 _e614 = sample_haze((base + ((n_2 * _e326) * 0.25)), g_3.haze_radius);
            c_2 = mix(_e608, _e614, g_3.haze);
        }
        if ((g_3.light_spill > 0.0)) {
            float _e624 = _group_0_binding_0_fs.quality;
            local_12 = (_e624 < 1.5);
        } else {
            local_12 = false;
        }
        bool _e628 = local_12;
        if (_e628) {
            float e_2 = ((g_3.light_spill * (1.0 - (0.5 * g_3.tint.z))) * exp((-(depth_1) / max((g_3.inner_height * 0.8), 1.0))));
            if ((e_2 > 0.008)) {
                float _e653 = _group_0_binding_0_fs.ppp;
                vec2 q_4 = (p_8 + (n_2 * ((g_3.inner_height * 0.8) + (6.0 * _e653))));
                vec3 _e659 = c_2;
                float _e662 = _group_0_binding_0_fs.ppp;
                vec3 _e665 = sample_wide(q_4, (14.0 * _e662));
                vec3 _e667 = vibrance(_e665, 1.5);
                c_2 = mix(_e659, _e667, e_2);
            }
        }
        vec3 _e669 = c_2;
        float _e670 = luma(_e669);
        float _e674 = tone(_e670, g_3.face_lo, g_3.face_hi, g_3.face_slope);
        vec3 _e675 = c_2;
        vec3 _e680 = colored(_e674, ((_e675 - vec3(_e670)) * g_3.saturation));
        vec3 _e681 = c_2;
        c_2 = mix(_e681, _e680, op);
        float ta = (_e5.tint.w * op);
        if ((ta > 0.0)) {
            vec3 toned = ((_e5.tint.xyz * (0.86 + (0.26 * _e670))) + vec3((0.05 * _e670)));
            vec3 _e699 = c_2;
            c_2 = mix(_e699, mix(_e5.tint.xyz, toned, g_3.tint.w), ta);
        }
        float _e711 = _group_0_binding_0_fs.ppp;
        float body = max(min((_e5.half_ * 0.95), (34.0 * _e711)), 1.0);
        float e_3 = (1.0 - smoothstep(0.0, body, depth_1));
        float _e723 = strip;
        shaded = ((((e_3 * e_3) * near) * (1.0 - _e723)) * (1.0 - g_3.edge_sides));
        if (((g_3.inner_shadow * g_3.edge_sides) > 0.001)) {
            float _e737 = shaded;
            float _e738 = inner_ring(g_3, p_8);
            shaded = (_e737 + (_e738 * g_3.edge_sides));
        }
        vec3 _e742 = c_2;
        float _e744 = shaded;
        c_2 = (_e742 * (1.0 - ((g_3.inner_shadow * _e744) * op)));
        vec3 _e750 = c_2;
        c_2 = mix(_e750, vec3(1.0), (((((g_3.inner_glow * e_3) * e_3) * far) * op) * (1.0 - g_3.edge_sides)));
        vec3 _e763 = c_2;
        float _e764 = ring;
        c_2 = (_e763 * (1.0 - ((shadow * _e764) * op)));
        float _e772 = _group_0_binding_0_fs.ppp;
        float _e780 = _group_0_binding_0_fs.ppp;
        float _e786 = gauss((max((sd - (0.18 * _e772)), 0.0) / max((0.4 * _e780), 0.7)));
        float edge = (_e786 * (1.0 - g_3.edge_sides));
        if ((edge > 0.01)) {
            local_13 = (g_3.dark_edge > 0.0);
        } else {
            local_13 = false;
        }
        bool _e799 = local_13;
        if (_e799) {
            vec2 q_5 = mix((p_8 - (n_2 * _e5.half_)), g_3.origin, 0.8);
            float _e811 = _group_0_binding_0_fs.ppp;
            vec3 _e815 = sample_wide(q_5, max((_e5.half_ * 0.85), (6.0 * _e811)));
            vec3 _e817 = vibrance(_e815, 10.0);
            vec3 line_c = (_e817 * 0.5);
            float by_light = (1.0 - (0.92 * smoothstep(0.1, 0.8, far)));
            vec3 _e827 = c_2;
            c_2 = mix(_e827, line_c, (((g_3.dark_edge * edge) * op) * by_light));
        }
        float _e837 = gauss((sd / max(g_3.rim_width, 0.9)));
        float _e841 = _group_0_binding_0_fs.ppp;
        float halo = ((exp((-(depth_1) / max((2.0 * _e841), 0.8))) * min((g_3.inner_glow * 2.4), 0.6)) * smoothstep(0.0, 0.5, far));
        float dir = min((((1.0 - (0.9 * g_3.dark_edge)) * pow(near, 1.6)) + pow(far, 1.2)), 1.0);
        float by_light_1 = (((g_3.rim_base + ((1.0 - g_3.rim_base) * dir)) * _e837) + (dir * halo));
        float level = (n_2.y * n_2.y);
        float _e887 = _group_0_binding_0_fs.ppp;
        float by_level = (level * (_e837 + (g_3.inner_glow * exp((-(depth_1) / max((2.7 * _e887), 1.0))))));
        vec3 _e899 = c_2;
        vec3 _e901 = vibrance(_e899, 1.4);
        vec3 rim_rgb = mix(vec3(1.0), min(((_e901 * 1.5) + vec3(0.15)), vec3(1.0)), 0.25);
        vec3 _e912 = c_2;
        c_2 = mix(_e912, rim_rgb, (clamp(((g_3.rim * by_light_1) * (1.0 - g_3.edge_sides)), 0.0, 1.0) * op));
        float added = ((((g_3.rim * by_level) * mix(0.33, 0.72, g_3.tint.z)) * g_3.edge_sides) * op);
        vec3 _e935 = c_2;
        c_2 = min((_e935 + vec3(added)), vec3(1.0));
        vec3 _e941 = c_2;
        c_2 = mix(_e941, vec3(1.0), (_e5.brightness * op));
        if ((_e5.glow.z > 0.001)) {
            vec2 q_6 = ((p_8 - _e5.glow.xy) / vec2(max(g_3.glow_radius, 1.0)));
            float w_2 = (_e5.glow.z * (0.27 + (0.73 * exp((-(dot(q_6, q_6)) * 1.6)))));
            vec3 _e973 = c_2;
            vec3 _e976 = c_2;
            vec3 _e977 = c_2;
            float _e978 = luma(_e977);
            vec3 lit = ((1.0 + w_2) * (_e973 + ((0.42 * w_2) * (_e976 - vec3(_e978)))));
            vec3 _e984 = c_2;
            vec3 pale = mix(_e984, vec3(1.0), (0.25 * w_2));
            vec3 _e990 = c_2;
            c_2 = mix(_e990, clamp(mix(lit, pale, _e5.tint.w), vec3(0.0), vec3(1.0)), op);
        }
        float fade = smoothstep(0.0, 0.25, op);
        float a_2 = (_e14 * fade);
        vec3 _e1004 = c_2;
        vec4 _e1012 = under;
        out_ = (vec4((clamp(_e1004, vec3(0.0), vec3(1.0)) * a_2), a_2) + (_e1012 * (1.0 - a_2)));
    }
    vec4 _e1017 = out_;
    return _e1017;
}

void main() {
    vec4 pos = gl_FragCoord;
    float _e4 = _group_0_binding_0_fs.height;
    vec2 _e10 = _group_0_binding_0_fs.offset;
    vec2 p_9 = (vec2(pos.x, (_e4 - pos.y)) + _e10);
    Glass _e14 = _group_0_binding_3_fs[0];
    vec4 _e15 = shade(_e14, p_9);
    // 여기부터 Wing이 더한 것: 일하는 동안 유리 둘레를 도는 빛
    float power = _e14.pad.x;
    if (power > 0.001 && _e15.a < 1.0) {
        GShape body = _group_0_binding_4_fs[0];
        float away = max(field_d(_e14.shape_start, _e14.shape_count, _e14.fuse, p_9), 0.0) / _group_0_binding_0_fs.ppp;
        vec2 to = (p_9 - body.center) / body.half_;
        float round_ = atan(to.y, to.x) / 6.2831853;
        float t = _group_0_binding_0_fs.time;
        vec3 hue = 0.60 + 0.40 * cos(6.2831853 * (round_ + t * 0.22 + vec3(0.0, 0.30, 0.62)));
        float beat = 0.75 + 0.25 * sin(12.566371 * round_ - t * 3.2);
        float a = min(power, 1.2) * beat * 0.85 * exp(-pow(away / 10.0, 1.35)) * smoothstep(27.0, 18.0, away);
        _e15 += vec4(hue * a, a * 0.8) * (1.0 - _e15.a);
    }
    _fs2p_location0 = _e15;
    return;
}

