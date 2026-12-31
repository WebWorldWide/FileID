using FileID.Theme.Motion;

namespace FileID.Services;

internal static class AppearanceApplier
{
    public static void Apply(AppSettings settings)
    {
        LavaLampMode.Instance.Intensity = settings.LavaMode switch
        {
            AppSettings.LavaModeCalm => LampIntensity.Calm,
            AppSettings.LavaModeOff => LampIntensity.Off,
            _ => LampIntensity.Full,
        };
        TextScaler.Instance.Size = settings.TextSize;
    }
}
