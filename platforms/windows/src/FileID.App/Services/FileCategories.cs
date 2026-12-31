using System.IO;

namespace FileID.Services;

/// <summary>Display categories subdivide the engine's opaque files without changing stored kinds.</summary>
internal static class FileCategories
{
    private static readonly string[] Projects = ["uproject", "uplugin", "unity", "godot", "gmx", "yyp", "rpgproject", "rmmzproject"];
    private static readonly string[] Assets = ["uasset", "umap", "uexp", "ubulk", "prefab", "unitypackage", "tscn", "tres", "gd", "gdshader", "vpk", "vmt", "vtf", "bsp", "wad", "pk3", "mcworld", "mcpack"];
    private static readonly string[] Packages = ["pak", "pck", "assetbundle", "utoc", "ucas", "bsa", "ba2", "rpf", "mpq", "gma"];
    private static readonly string[] Saves = ["sav", "save", "ess", "fos", "sgm", "srm", "rpgsave", "rmmzsave"];
    private static readonly string[] Archives = ["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "zst", "tgz", "cab", "iso", "dmg", "lz4", "lzma", "cpio", "arj"];

    private static string OtherLabel(string path)
    {
        var suffix = Path.GetExtension(path);
        if (suffix.Length < 2 || suffix.Length > 17) return "File";
        var ext = suffix[1..].ToLowerInvariant();
        if (Projects.Contains(ext)) return "Game project";
        if (Assets.Contains(ext)) return "Game asset";
        if (Packages.Contains(ext)) return "Game package";
        if (Saves.Contains(ext)) return "Game save";
        return Archives.Contains(ext) ? "Archive" : "File";
    }

    internal static string Label(string kind, string path) => kind switch
    {
        "image" => "Image",
        "video" => "Video",
        "audio" => "Audio",
        "pdf" => "PDF",
        "doc" => "Document",
        "model" => "3D model",
        "other" => OtherLabel(path),
        _ => "File",
    };

    internal static bool Matches(string filter, string kind, string path)
    {
        if (filter == "all") return true;
        if (!kind.Equals("other", StringComparison.OrdinalIgnoreCase)) return filter.Equals(kind, StringComparison.OrdinalIgnoreCase);
        return filter == (OtherLabel(path) switch { "File" => "other", "Archive" => "archive", _ => "game" });
    }

    // Both the SQL and the tile use the same built-in suffixes. Never interpolate user input.
    private static readonly string GamesSql = string.Join("','", Projects.Concat(Assets).Concat(Packages).Concat(Saves));
    private static readonly string ArchivesSql = string.Join("','", Archives);

    internal static string KindSql(string prefix) =>
        $"CASE WHEN {prefix}kind = 'other' THEN CASE " +
        $"WHEN lower({prefix}extension) IN ('{GamesSql}') THEN 'game' " +
        $"WHEN lower({prefix}extension) IN ('{ArchivesSql}') THEN 'archive' " +
        $"ELSE 'other' END ELSE {prefix}kind END";

    internal static string FilterSql(string? kind, string prefix = "") => kind switch
    {
        null or "" or "all" => "",
        "other" or "game" or "archive" => $" AND {prefix}kind = 'other' AND ({KindSql(prefix)}) = $kind",
        _ => $" AND {prefix}kind = $kind",
    };
}
