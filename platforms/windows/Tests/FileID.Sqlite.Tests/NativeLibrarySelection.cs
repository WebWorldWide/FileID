using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace FileID.Sqlite.Tests;

internal static class NativeLibrarySelection
{
    [ModuleInitializer]
    internal static void Install()
    {
        var path = Environment.GetEnvironmentVariable("FILEID_SQLITE_NATIVE");
        if (string.IsNullOrEmpty(path)) return;
        NativeLibrary.SetDllImportResolver(typeof(SqliteConnection).Assembly, (name, _, _) =>
            name == "e_sqlite3" ? NativeLibrary.Load(path) : 0);
    }
}

internal sealed class TempDirectory : IDisposable
{
    public TempDirectory(string? name = null)
    {
        Path = System.IO.Path.Combine(System.IO.Path.GetTempPath(), "fileid-sqlite-tests", name ?? Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(Path);
    }

    public string Path { get; }

    public string File(string name) => System.IO.Path.Combine(Path, name);

    public void Dispose()
    {
        SqliteConnection.ClearAllPools();
        try
        {
            Directory.Delete(Path, recursive: true);
        }
        catch (IOException)
        {
        }
    }
}

internal static class Db
{
    public static SqliteConnection Create(string path)
    {
        var connection = new SqliteConnection(path, SqliteOpenMode.ReadWriteCreate);
        connection.Open();
        return connection;
    }

    public static int Exec(this SqliteConnection connection, string sql)
    {
        using var command = connection.CreateCommand();
        command.CommandText = sql;
        return command.ExecuteNonQuery();
    }

    public static object? Scalar(this SqliteConnection connection, string sql, params (string Name, object? Value)[] parameters)
    {
        using var command = connection.CreateCommand();
        command.CommandText = sql;
        foreach (var (name, value) in parameters) command.Parameters.AddWithValue(name, value);
        return command.ExecuteScalar();
    }
}
