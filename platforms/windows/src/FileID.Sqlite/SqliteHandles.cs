using System.Runtime.InteropServices;

namespace FileID.Sqlite;

internal sealed class SqliteDatabaseHandle : SafeHandle
{
    public SqliteDatabaseHandle()
        : base(0, ownsHandle: true)
    {
    }

    public override bool IsInvalid => handle == 0;

    // sqlite3_interrupt is documented as safe from any thread; the ref count keeps the handle from closing underneath it.
    internal void Interrupt()
    {
        var added = false;
        try
        {
            DangerousAddRef(ref added);
            NativeMethods.sqlite3_interrupt(handle);
        }
        catch (ObjectDisposedException)
        {
        }
        finally
        {
            if (added) DangerousRelease();
        }
    }

    // close_v2 defers the close until every statement is finalized, so finalizer order between handles does not matter.
    protected override bool ReleaseHandle() => NativeMethods.sqlite3_close_v2(handle) == NativeMethods.SQLITE_OK;
}

internal sealed class SqliteStatementHandle : SafeHandle
{
    public SqliteStatementHandle()
        : base(0, ownsHandle: true)
    {
    }

    public override bool IsInvalid => handle == 0;

    protected override bool ReleaseHandle()
    {
        _ = NativeMethods.sqlite3_finalize(handle);
        return true;
    }
}
