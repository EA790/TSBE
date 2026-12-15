using System.Runtime.InteropServices;

namespace Tsbe.Gameplay;

/// <summary>
/// The gameplay side of the engine never owns simulation state that must be
/// shared with the editor. Navigation, physics and feature reporting stay in
/// Rust; this interface is the narrow cord the C# layer talks through.
/// </summary>
/// <remarks>
/// The symbols match <c>core-rust/crates/tsbe-native/src/lib.rs</c> exactly:
/// <c>tsbe_worker_start</c>, <c>tsbe_submit_navmesh_path</c>,
/// <c>tsbe_take_json</c>, <c>tsbe_wait_json</c>, <c>tsbe_run_now</c> and
/// <c>tsbe_free_string</c>. No generated binding is required for this
/// boundary, and the ABI is stable because it is already the Tauri boundary.
/// </remarks>
public interface ITsbeCore
{
    /// <summary>Starts the Rust worker if it is not already running.</summary>
    void Start();

    /// <summary>Queues a navmesh path request and returns its job id.</summary>
    ulong SubmitNavMeshPath(string rows, Vec3 from, Vec3 to);

    /// <summary>Collects a finished job without blocking; null means "not yet".</summary>
    string? TakeJson(ulong job);

    /// <summary>Blocks until the job finishes.</summary>
    string WaitJson(ulong job);

    /// <summary>Runs a synchronous command such as <c>run_all</c> or <c>keys</c>.</summary>
    string RunNow(string kind);
}

/// <summary>Raised when libtsbe_native cannot be loaded or a call traps.</summary>
public sealed class TsbeCoreUnavailableException : Exception
{
    public TsbeCoreUnavailableException(string message, Exception? inner = null)
        : base(message, inner) { }
}

/// <summary>P/Invoke binding for the Rust native library.</summary>
public sealed class TsbeNativeCore : ITsbeCore
{
    private const string Library = "tsbe_native";

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void tsbe_worker_start();

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern ulong tsbe_submit_navmesh_path(
        [MarshalAs(UnmanagedType.LPUTF8Str)] string rows,
        float fromX, float fromZ, float toX, float toZ);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr tsbe_take_json(ulong id);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr tsbe_wait_json(ulong id);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr tsbe_run_now([MarshalAs(UnmanagedType.LPUTF8Str)] string kind);

    [DllImport(Library, CallingConvention = CallingConvention.Cdecl)]
    private static extern void tsbe_free_string(IntPtr pointer);

    public void Start() => Guard("tsbe_worker_start", static () => tsbe_worker_start());

    public ulong SubmitNavMeshPath(string rows, Vec3 from, Vec3 to)
    {
        ArgumentNullException.ThrowIfNull(rows);
        return Guard("tsbe_submit_navmesh_path",
            () => tsbe_submit_navmesh_path(rows, from.X, from.Z, to.X, to.Z));
    }

    public string? TakeJson(ulong job) => Own(Guard("tsbe_take_json", () => tsbe_take_json(job)));

    public string WaitJson(ulong job) => Own(Guard("tsbe_wait_json", () => tsbe_wait_json(job)))
        ?? throw new TsbeCoreUnavailableException("the Rust worker returned no result for the job");

    public string RunNow(string kind) => Own(Guard("tsbe_run_now", () => tsbe_run_now(kind)))
        ?? throw new TsbeCoreUnavailableException("tsbe_run_now returned null");

    private static string? Own(IntPtr pointer)
    {
        if (pointer == IntPtr.Zero)
        {
            return null;
        }
        try
        {
            return Marshal.PtrToStringUTF8(pointer);
        }
        finally
        {
            tsbe_free_string(pointer);
        }
    }

    private static T Guard<T>(string symbol, Func<T> call)
    {
        try
        {
            return call();
        }
        catch (DllNotFoundException error)
        {
            throw Unavailable(symbol, error);
        }
        catch (EntryPointNotFoundException error)
        {
            throw Unavailable(symbol, error);
        }
    }

    private static void Guard(string symbol, Action call)
    {
        try
        {
            call();
        }
        catch (DllNotFoundException error)
        {
            throw Unavailable(symbol, error);
        }
        catch (EntryPointNotFoundException error)
        {
            throw Unavailable(symbol, error);
        }
    }

    private static TsbeCoreUnavailableException Unavailable(string symbol, Exception inner) =>
        new($"cannot reach {symbol} in libtsbe_native. Build it with " +
            "`cargo build -p tsbe-native --release`, then put the resulting " +
            "libtsbe_native.so on LD_LIBRARY_PATH (Windows: rename to " +
            "tsbe_native.dll beside the game executable).", inner);
}
