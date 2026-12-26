struct Pairs {
    @location(0) a: vec2<u32>,
    @location(1) b: vec2<u32>,
    @location(2) c: vec2<u32>,
    @location(3) d: vec2<u32>,
    @location(4) e: vec2<u32>,
}

struct Record {
    first: vec2<u32>,
    second: vec2<u32>,
    third: vec2<u32>,
    corner: vec2<f32>,
}

fn record(pairs: Pairs, vertex_index: u32) -> Record {
    switch vertex_index % 3u {
        case 0u: {
            return Record(pairs.c, pairs.d, pairs.e, vec2<f32>(-1.7320508, -1.0));
        }
        case 1u: {
            return Record(pairs.b, pairs.c, pairs.d, vec2<f32>(1.7320508, -1.0));
        }
        default: {
            return Record(pairs.a, pairs.b, pairs.c, vec2<f32>(0.0, 2.0));
        }
    }
}

fn color_of(word: u32) -> vec3<f32> {
    return vec3<f32>((vec3<u32>(word) >> vec3<u32>(0u, 10u, 20u)) & vec3<u32>(1023u)) / 1023.0;
}
