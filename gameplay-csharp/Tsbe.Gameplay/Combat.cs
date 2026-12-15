namespace Tsbe.Gameplay;

/// <summary>
/// Health with armour and a one-shot death event. Damage is floored at zero and
/// healing is capped, so a UI cannot show a negative bar.
/// </summary>
public sealed class Health
{
    private float _current;
    private float _max;

    public Health(float max, float armour = 0f)
    {
        if (!(max > 0f) || !float.IsFinite(max))
        {
            throw new ArgumentOutOfRangeException(nameof(max), "a health pool needs a positive maximum");
        }
        if (!float.IsFinite(armour) || armour < 0f || armour >= 1f)
        {
            throw new ArgumentOutOfRangeException(nameof(armour), "armour is a fraction in [0, 1)");
        }
        _max = max;
        _current = max;
        Armour = armour;
    }

    public event Action<Health>? Died;
    public event Action<Health, float>? Damaged;

    public float Max => _max;
    public float Current => _current;
    public float Armour { get; }
    public bool IsDead => _current <= 0f;
    public float Fraction => _max <= 0f ? 0f : Math.Clamp(_current / _max, 0f, 1f);

    /// <summary>Applies damage after armour. Returns the amount actually lost.</summary>
    public float ApplyDamage(float amount)
    {
        if (!float.IsFinite(amount) || amount <= 0f)
        {
            return 0f;
        }
        if (IsDead)
        {
            return 0f;
        }
        var effective = amount * (1f - Armour);
        var before = _current;
        _current = MathF.Max(0f, _current - effective);
        var lost = before - _current;
        Damaged?.Invoke(this, lost);
        if (IsDead)
        {
            Died?.Invoke(this);
        }
        return lost;
    }

    public float Heal(float amount)
    {
        if (!float.IsFinite(amount) || amount <= 0f || IsDead)
        {
            return 0f;
        }
        var before = _current;
        _current = MathF.Min(_max, _current + amount);
        return _current - before;
    }

    public void Revive(float fraction = 1f)
    {
        var clamped = Math.Clamp(float.IsFinite(fraction) ? fraction : 1f, 0.01f, 1f);
        _current = _max * clamped;
    }

    public void SetMax(float max, bool healToFull = false)
    {
        if (!(max > 0f) || !float.IsFinite(max))
        {
            throw new ArgumentOutOfRangeException(nameof(max));
        }
        var fraction = Fraction;
        _max = max;
        _current = healToFull ? max : max * fraction;
    }
}

/// <summary>A damage source. Position is used for falloff and for aggro.</summary>
public readonly record struct Attack(string Name, float Damage, float Range, Vec3 Origin)
{
    public bool InRange(Vec3 target) => Origin.DistanceXZ(target) <= Range;
}

/// <summary>
/// Resolves attacks between entities. Every refusal is reported, not ignored:
/// a melee hit on a dead target and an out-of-range hit are different bugs.
/// </summary>
public sealed class CombatSystem
{
    private readonly World _world;
    private readonly GameLog _log;

    public CombatSystem(World world, GameLog log)
    {
        _world = world ?? throw new ArgumentNullException(nameof(world));
        _log = log ?? throw new ArgumentNullException(nameof(log));
    }

    public int Kills { get; private set; }

    public Result<float> Strike(Entity attacker, Entity target, Attack attack)
    {
        ArgumentNullException.ThrowIfNull(attacker);
        ArgumentNullException.ThrowIfNull(target);
        if (!attacker.Alive)
        {
            return Result<float>.Failure($"{attacker.Name} is dead and cannot attack");
        }
        if (!target.Alive)
        {
            return Result<float>.Failure($"{target.Name} is already dead");
        }
        if (ReferenceEquals(attacker, target))
        {
            return Result<float>.Failure("an entity cannot attack itself");
        }
        var health = target.Component<Health>();
        if (health is null)
        {
            return Result<float>.Failure($"{target.Name} has no health pool");
        }
        if (!attack.InRange(target.Transform.Position))
        {
            var distance = attack.Origin.DistanceXZ(target.Transform.Position);
            _log.Debug("combat", $"{attacker.Name} missed {target.Name}: {distance:0.00} m > {attack.Range:0.00} m");
            return Result<float>.Failure($"out of range ({distance:0.00} m)");
        }

        // A kill can be reported before the damage is applied, so count it from
        // the transition rather than from `IsDead` alone.
        var wasAlive = !health.IsDead;
        var lost = health.ApplyDamage(attack.Damage);
        if (wasAlive && health.IsDead)
        {
            Kills++;
            target.Destroy();
            _log.Info("combat", $"{attacker.Name} killed {target.Name} with {attack.Name}");
        }
        return Result<float>.Success(lost);
    }
}

/// <summary>
/// Spawns agents within a budget. Refuses rather than overfilling the world,
/// which is what keeps a wave-based game from stalling on a slow device.
/// </summary>
public sealed class Spawner
{
    private readonly World _world;
    private readonly GameLog _log;
    private readonly Func<Entity, BtNode> _brain;

    public Spawner(World world, GameLog log, Func<Entity, BtNode> brain, int maximum = 64)
    {
        _world = world ?? throw new ArgumentNullException(nameof(world));
        _log = log ?? throw new ArgumentNullException(nameof(log));
        _brain = brain ?? throw new ArgumentNullException(nameof(brain));
        if (maximum < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(maximum));
        }
        Maximum = maximum;
    }

    public int Maximum { get; }
    public int Spawned { get; private set; }
    public int Refused { get; private set; }

    public Result<Entity> Spawn(string name, Vec3 at, float healthValue = 30f)
    {
        if (!at.IsFinite)
        {
            Refused++;
            return Result<Entity>.Failure("spawn position is not finite");
        }
        var live = _world.Entities.Count(e => e.Alive);
        if (live >= Maximum)
        {
            Refused++;
            _log.Warn("spawner", $"refused {name}: {live}/{Maximum} entities alive");
            return Result<Entity>.Failure($"world is at its {Maximum}-entity limit");
        }

        var entity = _world.Spawn(name);
        entity.Transform = Transform.At(at);
        var health = entity.Attach(new Health(healthValue));
        var spawned = entity;
        health.Died += _ => _log.Debug("spawner", $"{spawned.Name} died");
        entity.Add(new AiAgent(_brain(entity), _log));
        Spawned++;
        _log.Debug("spawner", $"spawned {name} at {at} ({Spawned} total)");
        return Result<Entity>.Success(entity);
    }
}
