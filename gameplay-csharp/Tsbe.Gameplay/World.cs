namespace Tsbe.Gameplay;

/// <summary>World-space placement. Yaw only: the gameplay layer has no roll or pitch.</summary>
public struct Transform
{
    public Vec3 Position;
    public float Yaw;
    public Vec3 Scale;

    public static Transform At(Vec3 position) =>
        new() { Position = position, Yaw = 0f, Scale = new Vec3(1f, 1f, 1f) };

    public readonly Vec3 Forward => new(MathF.Sin(Yaw), 0f, MathF.Cos(Yaw));
    public readonly Vec3 Right => new(MathF.Cos(Yaw), 0f, -MathF.Sin(Yaw));
}

/// <summary>Base class for every gameplay script.</summary>
public abstract class Behaviour
{
    public Entity Entity { get; internal set; } = null!;
    public bool Started { get; private set; }
    public bool Alive { get; internal set; } = true;

    internal void MarkStarted() => Started = true;

    protected internal virtual void OnStart() { }
    protected internal virtual void OnUpdate(float deltaSeconds) { }
    protected internal virtual void OnDestroy() { }
}

public sealed class Entity
{
    private readonly List<Behaviour> _behaviours = new();
    private readonly Dictionary<Type, object> _components = new();

    internal Entity(World owner, int id, string name)
    {
        Owner = owner;
        Id = id;
        Name = name;
        Transform = Transform.At(Vec3.Zero);
    }

    internal World Owner { get; }
    public int Id { get; }
    public string Name { get; set; }
    public Transform Transform;
    public bool Alive { get; internal set; } = true;
    public IReadOnlyList<Behaviour> Behaviours => _behaviours;

    /// <summary>Adds a script and returns it, already bound to this entity.</summary>
    public T Add<T>() where T : Behaviour, new() => Add(new T());

    /// <summary>
    /// Adds an existing script, for behaviours that need constructor arguments
    /// such as an AI tree. The entity binding is overwritten, so a script can
    /// never be attached to two entities by mistake.
    /// </summary>
    public T Add<T>(T behaviour) where T : Behaviour
    {
        ArgumentNullException.ThrowIfNull(behaviour);
        if (!Alive)
        {
            throw new InvalidOperationException("cannot attach a script to a destroyed entity");
        }
        if (behaviour.Entity is not null)
        {
            throw new InvalidOperationException(
                $"{behaviour.GetType().Name} is already attached to an entity");
        }
        behaviour.Entity = this;
        _behaviours.Add(behaviour);
        return behaviour;
    }

    /// <summary>
    /// Attaches a plain data component (health, inventory, aggro). Components are
    /// not ticked: they are state that behaviours read.
    /// </summary>
    public T Attach<T>(T component) where T : class
    {
        ArgumentNullException.ThrowIfNull(component);
        if (!Alive)
        {
            throw new InvalidOperationException("cannot attach a component to a destroyed entity");
        }
        if (!_components.TryAdd(typeof(T), component))
        {
            throw new InvalidOperationException($"{typeof(T).Name} is already attached");
        }
        return component;
    }

    public T? Component<T>() where T : class =>
        _components.TryGetValue(typeof(T), out var value) ? value as T : null;

    public bool Detach<T>() where T : class => _components.Remove(typeof(T));

    internal void ClearComponents() => _components.Clear();

    /// <summary>Destroys the entity and runs OnDestroy on its behaviours.</summary>
    public bool Destroy() => Owner.Destroy(this);

    public T? Get<T>() where T : Behaviour =>
        _behaviours.OfType<T>().FirstOrDefault(static b => b.Alive);

    public bool Remove<T>() where T : Behaviour
    {
        var behaviour = Get<T>();
        if (behaviour is null)
        {
            return false;
        }
        behaviour.Alive = false;
        return _behaviours.Remove(behaviour);
    }

    internal void DestroyBehaviours()
    {
        foreach (var behaviour in _behaviours.ToArray())
        {
            if (behaviour.Alive)
            {
                behaviour.Alive = false;
                behaviour.OnDestroy();
            }
        }
        _behaviours.Clear();
    }
}

/// <summary>
/// Deterministic scene of entities. Iteration is by ascending id so two runs
/// with the same input produce the same order, which the tests rely on.
/// </summary>
public sealed class World
{
    private readonly SortedDictionary<int, Entity> _entities = new();
    private int _nextId = 1;

    public int Count => _entities.Count;
    public IEnumerable<Entity> Entities => _entities.Values;

    public Entity Spawn(string name = "entity")
    {
        var entity = new Entity(this, _nextId++, name);
        _entities.Add(entity.Id, entity);
        return entity;
    }

    public T? Find<T>() where T : Behaviour =>
        _entities.Values.Select(static e => e.Get<T>()).FirstOrDefault(static b => b is not null);

    public bool Destroy(Entity entity)
    {
        if (entity is null || !entity.Alive || !_entities.TryGetValue(entity.Id, out var found))
        {
            return false;
        }
        entity.Alive = false;
        entity.DestroyBehaviours();
        entity.ClearComponents();
        return _entities.Remove(entity.Id);
    }

    /// <summary>
    /// Runs every live behaviour once: OnStart the first time, OnUpdate after.
    /// Entities destroyed during the frame are skipped by the snapshot check.
    /// </summary>
    public void Update(float deltaSeconds)
    {
        if (!float.IsFinite(deltaSeconds) || deltaSeconds <= 0f)
        {
            throw new ArgumentOutOfRangeException(nameof(deltaSeconds),
                deltaSeconds, "a world step needs a positive, finite delta");
        }
        foreach (var entity in _entities.Values.ToArray())
        {
            if (!entity.Alive)
            {
                continue;
            }
            foreach (var behaviour in entity.Behaviours.ToArray())
            {
                if (!behaviour.Alive)
                {
                    continue;
                }
                if (!behaviour.Started)
                {
                    behaviour.MarkStarted();
                    behaviour.OnStart();
                }
                if (behaviour.Alive && entity.Alive)
                {
                    behaviour.OnUpdate(deltaSeconds);
                }
            }
        }
    }
}
