# Blueprint Geometry Aggregates for Pawn

## Built-in types

Samp Engine now has two additional typed Blueprint aggregates:

- `Rotator`: three Pawn Float cells stored as a `Float:[3]` array.
- `Transform`: nine Pawn Float cells stored as a `Float:[9]` array.

These are Samp Engine value types implemented by the Rust Visual IR and Pawn generator.
They are not Unreal UObject instances and are not native SA-MP struct types.

## Component layout

### Rotator

| Index | Component | Meaning |
|---:|---|---|
| 0 | Pitch | Rotation around the lateral axis |
| 1 | Yaw | Heading |
| 2 | Roll | Rotation around the longitudinal axis |

The Make Rotator node accepts three Float inputs. Break Rotator returns those three Float values.

### Transform

| Index | Component |
|---:|---|
| 0 | Location.X |
| 1 | Location.Y |
| 2 | Location.Z |
| 3 | Rotation.Pitch |
| 4 | Rotation.Yaw |
| 5 | Rotation.Roll |
| 6 | Scale.X |
| 7 | Scale.Y |
| 8 | Scale.Z |

Make Transform takes Vector Location, Rotator Rotation, and Vector Scale.
Break Transform returns those same three typed aggregate values.

The default Transform is zero location, zero rotation, and unit scale:
`0, 0, 0, 0, 0, 0, 1, 1, 1`.

## Pawn representation and ABI

- Variables are emitted as fixed-size Float arrays.
- Temporary expressions are emitted as local Float arrays.
- Assignment copies every component; Pawn array values are not copied with scalar `=`.
- Function parameters use Pawn array/ref semantics. Composite arrays cannot be returned as scalar Pawn return values; use output parameters.
- The Rust emitter carries the original Visual operation through its normal SourceMap statement path.

## Scope boundary

Rotator and Transform are typed data containers and Make/Break operations.
This stage does not yet create a generic world object, scene component, or transform hierarchy.
World Location, Relative Location, applying a transform to a player/vehicle/object, and user-defined Struct declarations remain separate Blueprint roadmap stages.
