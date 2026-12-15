using System.Globalization;

namespace Tsbe.Gameplay;

/// <summary>
/// A right-handed, Y-up vector in metres. Float, not double: the renderer and
/// the Rust scene both use f32, and matching that keeps transforms bit-stable
/// when they cross the bridge.
/// </summary>
public readonly record struct Vec3(float X, float Y, float Z)
{
    public static readonly Vec3 Zero = new(0f, 0f, 0f);
    public static readonly Vec3 Up = new(0f, 1f, 0f);

    public static Vec3 operator +(Vec3 a, Vec3 b) => new(a.X + b.X, a.Y + b.Y, a.Z + b.Z);
    public static Vec3 operator -(Vec3 a, Vec3 b) => new(a.X - b.X, a.Y - b.Y, a.Z - b.Z);
    public static Vec3 operator -(Vec3 a) => new(-a.X, -a.Y, -a.Z);
    public static Vec3 operator *(Vec3 a, float s) => new(a.X * s, a.Y * s, a.Z * s);
    public static Vec3 operator *(float s, Vec3 a) => a * s;
    public static Vec3 operator /(Vec3 a, float s) => new(a.X / s, a.Y / s, a.Z / s);

    public float Length => MathF.Sqrt(X * X + Y * Y + Z * Z);
    public float LengthXZ => MathF.Sqrt(X * X + Z * Z);

    /// <summary>Horizontal distance, the only distance a nav agent walks.</summary>
    public float DistanceXZ(Vec3 other) => (this - other).LengthXZ;

    /// <summary>Zero-length input stays zero rather than becoming NaN.</summary>
    public Vec3 NormalizedXZ()
    {
        var length = LengthXZ;
        return length <= 1e-6f ? Zero : new Vec3(X / length, 0f, Z / length);
    }

    public Vec3 WithY(float y) => new(X, y, Z);

    public bool IsFinite => float.IsFinite(X) && float.IsFinite(Y) && float.IsFinite(Z);

    public override string ToString() =>
        string.Create(CultureInfo.InvariantCulture, $"({X:0.###}, {Y:0.###}, {Z:0.###})");
}
