// --- subpixel sprites --- //

// Subpixel sprites share the monochrome sprite layout and vertex shader.

struct SubpixelSpriteFragmentOutput {
    @location(0) @blend_src(0) foreground: vec4<f32>,
    @location(0) @blend_src(1) alpha: vec4<f32>,
}

@fragment
fn fs_subpixel_sprite(input: MonoSpriteVarying) -> SubpixelSpriteFragmentOutput {
    // A sprite drawn bigger than its tile, or rotated, samples past its outermost texel centers.
    let tile_position = clamp(
        input.tile_position, input.tile_texel_centers.xy, input.tile_texel_centers.zw);
    var sample = textureSample(t_sprite, s_sprite, tile_position).rgb;
    if (gamma_params.is_bgr != 0u) {
        sample = sample.bgr;
    }
    // Alpha clip after using the derivatives.
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return SubpixelSpriteFragmentOutput(vec4<f32>(0.0), vec4<f32>(0.0));
    }

    // A compositor needs a single coverage value for all channels. The
    // center sample corresponds to the grayscale glyph's pixel position.
    if (globals.grayscale_subpixel != 0u) {
        let coverage = input.color.a * apply_contrast_and_gamma_correction(
            sample.g, input.color.rgb, gamma_params.grayscale_enhanced_contrast,
            gamma_params.gamma_ratios);
        return SubpixelSpriteFragmentOutput(vec4<f32>(input.color.rgb, coverage), vec4<f32>(coverage));
    }

    let alpha_corrected = apply_contrast_and_gamma_correction3(sample, input.color.rgb, gamma_params.subpixel_enhanced_contrast, gamma_params.gamma_ratios);
    var out = SubpixelSpriteFragmentOutput();
    // Zero source alpha preserves destination alpha for ordinary subpixel text.
    out.foreground = vec4<f32>(input.color.rgb, 0.0);
    out.alpha = vec4<f32>(input.color.a * alpha_corrected, 1.0);
    return out;
}
