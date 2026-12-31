using System.ComponentModel;

namespace FileID.Theme.Motion;

public enum LampIntensity { Full, Calm, Off }

/// <summary>Only the app settings adapter changes the requested intensity.</summary>
public sealed class LavaLampMode : INotifyPropertyChanged
{
    public static LavaLampMode Instance { get; } = new();

    private LampIntensity _intensity;

    public LampIntensity Intensity
    {
        get => _intensity;
        set
        {
            if (_intensity == value) return;
            _intensity = value;
            PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Intensity)));
        }
    }

    public event PropertyChangedEventHandler? PropertyChanged;
}
