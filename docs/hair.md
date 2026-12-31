# Hair and fur

Scalp hair, brows, lashes, beards, body hair and fur are the same thing to DayDream: a list of groups. A group has its own guides, shape, material, physics, attachment and visibility, and none of them affect another group.

## Guides and strands

The document stores guides: a few hundred curves per group, rooted on triangles of the head, plus brushed multipliers for length, density, clump, curl and frizz. Presets and grooming only ever edit guides, so a project stays small and every setting remains adjustable afterwards.

`groom/strands.rs` derives the drawn strands from the guides. The same document always gives the same strands. Clumps, curls, frizz, braids and flyaways are offsets around the interpolated guide curve and are applied in that order, which keeps curl shape independent of how the hair is moving.

| Attachment | Behavior |
| --- | --- |
| `skin` | Each strand turns with the skin under its root. Brows, lashes, stubble, short fur. |
| `guides` | Strands follow two blended guides, which can be simulated. |
| `tie` | Like `guides`, but strands start around the guide, as in a ponytail. |

## Motion

`groom/sim.rs` simulates guides, not strands. It is an extended position-based solver with eight substeps per frame. Each segment is pulled towards its direction in the frame of the segment before it, which preserves curls and applies equal and opposite corrections so that hair cannot gain momentum by itself. On top of that:

- a hard length limit; coils can pull out to the length of their fiber and spring back,
- collision and friction against a distance field of the posed head, exact close to the skin,
- friction and pressure between neighbors through a grid, which keep hair together and keep its volume,
- drag and wind, sheltered by hair in front.

The groomed shape already includes gravity, so hair at rest does not sag and there is nothing to compensate for while grooming. `settle_hair` is the exception: it lets hair hang with its full weight and stores where it ends up.

The motion preview never changes the document. "Keep this shape" writes the current simulated shape back as one undo step.

## Drawing

Rest positions of all strand points are stored in floating point textures. When guides or the skin move, one fragment pass poses every point on the GPU and a second one computes how much of the key light reaches it. The strands are instanced camera-facing ribbons, at least about a pixel wide. A thinner strand covers a random share of its pixels that matches its real width.

- Scattering follows Marschner et al. 2003 with the azimuthal fits of Karis 2016. Color comes from the absorption of melanin, with a separate dye.
- Light passing through many hairs uses the dual scattering approximation (Zinke et al. 2008).
- Shadows inside the hair and on the skin use deep opacity maps (Yuksel and Keyser 2008).
- Openness to the sky and to secondary lights is computed once when strands are built, for each strand point and for the skin below and beside the hair.

Any prefix of the strands covers the group evenly, so detail is reduced by drawing fewer, wider strands as the head gets smaller on screen. The skin below dense hair and fur takes on its color, which stands in for hairs that are not drawn. Reduced quality draws less than half of them.

While the camera, a brush or the simulation keeps changing the picture, hair is lit at the points of each strand instead of at every pixel, and part of the strands is left out when frames take too long. Everything is back as soon as things come to rest. While a slider or a brush changes the strands themselves, only a quarter of them is built.

A still view averages several jittered images, which removes the remaining aliasing and noise. A film quality capture draws every strand, averages 96 images and spreads the key light over its real size.

## Limits

- Guides are simulated, so two strands of the same lock never collide with each other.
- Hair does not push back on the skin.
- Exported GLB files contain the groomed shape as ribbons, without motion or the hair material.

## References

- Marschner et al., "Light Scattering from Human Hair Fibers", 2003
- Zinke et al., "Dual Scattering Approximation for Fast Multiple Scattering in Hair", 2008
- Karis, "Physically Based Hair Shading in Unreal", 2016
- Yuksel and Keyser, "Deep Opacity Maps", 2008
- Macklin et al., "XPBD: Position-Based Simulation of Compliant Constrained Dynamics", 2016
- Iben et al., "Artistic Simulation of Curly Hair", 2013, for curls as offsets around a simulated core
