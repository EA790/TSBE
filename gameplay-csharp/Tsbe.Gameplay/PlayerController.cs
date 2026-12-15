namespace Tsbe.Gameplay;

/// <summary>One frame of player intent, filled by the host from touch, keys or a gamepad.</summary>
public readonly record struct InputFrame(float MoveX, float MoveZ, bool Jump, bool Sprint)
{
    public static readonly InputFrame Idle = new(0f, 0f, false, false);
}

/// <summary>
/// Kinematic character movement. Gravity is integrated by hand rather than by
/// the physics world because a character controller must stay responsive at the
/// fixed tick even when the physics scene is paused.
/// </summary>
public sealed class PlayerController : Behaviour
{
    public const float Gravity = -9.81f;
    public const float JumpSpeed = 4.2f;
    public const float TerminalFall = -20f;
    public const float WalkSpeed = 3.2f;
    public const float SprintMultiplier = 1.6f;

    public InputFrame Input { get; set; } = InputFrame.Idle;
    public float VerticalVelocity { get; private set; }
    public bool Grounded { get; private set; } = true;
    public float GroundHeight { get; private set; }

    /// <summary>One fixed tick. Horizontal motion first, then vertical.</summary>
    public void Tick(float deltaSeconds)
    {
        if (!float.IsFinite(deltaSeconds) || deltaSeconds <= 0f)
        {
            return;
        }

        var x = Math.Clamp(Input.MoveX, -1f, 1f);
        var z = Math.Clamp(Input.MoveZ, -1f, 1f);
        var wish = new Vec3(x, 0f, z);
        if (wish.LengthXZ > 1f)
        {
            wish = wish.NormalizedXZ();
        }

        var speed = WalkSpeed * (Input.Sprint ? SprintMultiplier : 1f);
        var position = Entity.Transform.Position + wish * (speed * deltaSeconds);

        if (Input.Jump && Grounded)
        {
            VerticalVelocity = JumpSpeed;
            Grounded = false;
        }

        VerticalVelocity = MathF.Max(TerminalFall, VerticalVelocity + Gravity * deltaSeconds);
        position = position.WithY(position.Y + VerticalVelocity * deltaSeconds);
        if (position.Y <= GroundHeight)
        {
            position = position.WithY(GroundHeight);
            VerticalVelocity = 0f;
            Grounded = true;
        }
        else
        {
            // Stepping off a ledge or starting in the air must not leave the
            // controller claiming it is grounded.
            Grounded = false;
        }

        if (!wish.IsFinite || wish.LengthXZ > 0.01f)
        {
            Entity.Transform.Yaw = MathF.Atan2(wish.X, wish.Z);
        }
        Entity.Transform.Position = position;
    }

    protected internal override void OnUpdate(float deltaSeconds) => Tick(deltaSeconds);
}

/// <summary>
/// Fixed-timestep accumulator. The presentation frame may be 16.7 ms, 8 ms or
/// 33 ms; gameplay always sees 1/60 s so behaviour is reproducible. A long
/// stall is capped rather than replayed forever (the "spiral of death").
/// </summary>
public sealed class FixedClock
{
    /// <summary>Exact tick length in double precision, so long sums do not drift.</summary>
    public const double StepSeconds = 1d / 60d;
    public const float Step = (float)StepSeconds;

    public FixedClock(int maxCatchUp = 5)
    {
        if (maxCatchUp < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(maxCatchUp));
        }
        MaxCatchUp = maxCatchUp;
    }

    public int MaxCatchUp { get; }
    public double Accumulator { get; private set; }
    public long TotalSteps { get; private set; }

    /// <summary>Runs up to <see cref="MaxCatchUp"/> steps; returns how many ran.</summary>
    public int Advance(double elapsedSeconds, Action<float> step)
    {
        ArgumentNullException.ThrowIfNull(step);
        if (!double.IsFinite(elapsedSeconds) || elapsedSeconds <= 0d)
        {
            return 0;
        }

        Accumulator += Math.Min(elapsedSeconds, 0.25d);
        var steps = 0;
        while (Accumulator >= StepSeconds && steps < MaxCatchUp)
        {
            Accumulator -= StepSeconds;
            step(Step);
            steps++;
            TotalSteps++;
        }
        if (steps == MaxCatchUp)
        {
            // Drop the backlog; keeping it would make the next frames stall too.
            Accumulator = Math.Min(Accumulator, StepSeconds);
        }
        return steps;
    }
}
