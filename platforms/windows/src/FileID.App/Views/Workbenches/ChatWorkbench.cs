using System.ComponentModel;
using System.IO;
using FileID.IpcSchema;
using FileID.Services;
using FileID.Theme.Motion;
using FileID.ViewModels;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace FileID.Views.Workbenches;

internal sealed partial class ChatWorkbench : WorkbenchPanel
{
    private readonly TextBox _input = new() { PlaceholderText = "Ask about your files…", MaxLength = 2000, MinWidth = 0 };
    private readonly CheckBox _useModel = new() { Content = "Written answers from local AI (not available on Windows)", IsChecked = false, IsEnabled = ChatFrontendPolicy.SupportsModelGeneration };
    private readonly StackPanel _messageList = new() { Spacing = 20, Padding = new Thickness(0, 4, 0, 4) };
    private readonly StackPanel _actionsHost = new() { Spacing = 8, Margin = new Thickness(12, 12, 12, 4), Visibility = Visibility.Collapsed };
    private IReadOnlyList<ChatAction> _actions = Array.Empty<ChatAction>();
    private readonly ScrollViewer _messageScroll;
    private readonly List<MessageView> _messageViews = new();
    private readonly StackPanel _busy = new() { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed };
    private readonly ListView _citations = new() { Height = 180, IsItemClickEnabled = true };
    private readonly TextBlock _sourcesEmpty = Meta("Sources for this answer appear here. Select one to open it.");
    private IReadOnlyList<CatalogHit> _sourceHits = Array.Empty<CatalogHit>();
    private int? _openedSource;
    private string? _lastScrolledID;
    private readonly Brush _gold = ThemeHelper.GetBrushSafe("GoldBrush");
    private readonly Brush _ai = ThemeHelper.GetBrushSafe("AiBrush");
    private readonly Brush _text1 = ThemeHelper.GetBrushSafe("Text1Brush");
    private readonly Brush _text2 = ThemeHelper.GetBrushSafe("Text2Brush");
    private readonly Brush _text3 = ThemeHelper.GetBrushSafe("Text3Brush");
    private readonly Brush _hairlineStrong = ThemeHelper.GetBrushSafe("HairlineStrongBrush");
    private readonly ScrollViewer _composeScroll = new() { HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
    private readonly Grid _starters = new() { ColumnSpacing = 10, RowSpacing = 8 };
    private readonly Flyout _options = new();
    private readonly Brush _chipFill = ThemeHelper.GetBrushSafe("WhiteSubtleFillBrush");
    private readonly Brush _chipActiveFill = ThemeHelper.GetBrushSafe("GoldSelectedBackgroundBrush");
    private readonly Brush _chipActiveStroke = ThemeHelper.GetBrushSafe("GoldSelectedStrokeBrush");
    private readonly EvidencePanel _evidence;
    private readonly ChatRequestState _request = new();
    private readonly ChatPresentationRevision _presentation = new();
    private readonly Button _stop;
    private readonly Button _send;
    private readonly Button _clear;
    private CancellationTokenSource? _sendObservation;
    private string? _conversationID;
    private readonly TextBlock _sourcesCount = Meta("");
    private readonly Expander _sourcesExpander;
    private readonly StackPanel _empty = new() { Spacing = 8, Margin = new Thickness(0, 0, 0, 10) };

    public ChatWorkbench() : base("Chat")
    {
        _evidence = new EvidencePanel(message => Status.Text = message);
        _clear = Ghost(ActionButton("Clear conversation", ClearAsync));
        _clear.MinHeight = 40;
        _clear.Click += (_, _) => _options.Hide();
        SyncClear(hasContent: false);
        var conversation = new StackPanel { Padding = new Thickness(20, 20, 20, 12), Spacing = 12 };
        conversation.Children.Add(_needsScan);
        conversation.Children.Add(_messageList);
        conversation.Children.Add(_selectionHost);
        conversation.Children.Add(_actionsHost);
        conversation.Children.Add(_busy);
        _messageScroll = new ScrollViewer
        {
            Content = conversation,
            MaxWidth = 880,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };
        AutomationProperties.SetName(_messageScroll, "Conversation");
        BuildEmptyState();
        Inputs.Children.Add(_empty);
        BuildNeedsScanState();
        var busyText = Meta("Searching your library…");
        busyText.Foreground = _ai;
        busyText.VerticalAlignment = VerticalAlignment.Center;
        _busy.Children.Add(new ProgressBar { IsIndeterminate = true, Width = 60, VerticalAlignment = VerticalAlignment.Center });
        _busy.Children.Add(busyText);
        _input.AcceptsReturn = false;
        _input.MinHeight = 48;
        _input.VerticalContentAlignment = VerticalAlignment.Center;
        _input.Padding = new Thickness(12, 13, 8, 10);
        _input.FontSize = 15;
        _input.CornerRadius = new CornerRadius(10);
        AutomationProperties.SetName(_input, "Ask about your files");
        AutomationProperties.SetHelpText(_input, "Press Enter to send. Up to 2,000 characters.");
        _send = Primary(ActionButton("Send", SendAsync));
        _send.MinHeight = 48;
        _send.MinWidth = 64;
        _send.CornerRadius = new CornerRadius(10);
        AutomationProperties.SetName(_send, "Send");
        var send = _send;
        _input.KeyDown += (_, e) => DebugLog.SafeRun("ChatWorkbench.ReturnSends", () =>
        {
            if (e.Key != Windows.System.VirtualKey.Enter || !send.IsEnabled) return;
            e.Handled = true;
            Run(SendAsync);
        });
        _input.TextChanged += (_, _) => SyncSend();
        SyncSend();
        Inputs.Children.Add(_scopeRow);
        var more = Ghost(new Button
        {
            Width = 40, Height = 44, Padding = new Thickness(0), Content = new FontIcon { Glyph = "\uE712", FontSize = 18 },
            Flyout = _options, VerticalAlignment = VerticalAlignment.Center,
        });
        ToolTipService.SetToolTip(more, "Chat options");
        AutomationProperties.SetName(more, "Chat options");
        var composerRow = new Grid { ColumnSpacing = 8 };
        composerRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        composerRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        composerRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(_send, 1);
        Grid.SetColumn(more, 2);
        composerRow.Children.Add(_input);
        composerRow.Children.Add(_send);
        composerRow.Children.Add(more);
        Inputs.Children.Add(composerRow);
        Inputs.Children.Add(_starters);
        var options = new StackPanel { Spacing = 8, MaxWidth = 280 };
        options.Children.Add(SectionLabel("Chat options"));
        options.Children.Add(Meta("Searches names, tags, descriptions, chapters and file text. History stays on this device."));
        if (ChatFrontendPolicy.SupportsModelGeneration) options.Children.Add(_useModel);
        options.Children.Add(_readingNote);
        var refresh = Ghost(ActionButton("Refresh history", HistoryAsync));
        refresh.MinHeight = 40;
        refresh.Click += (_, _) => _options.Hide();
        options.Children.Add(refresh);
        options.Children.Add(_clear);
        _options.Content = options;

        var sources = new Grid { Padding = new Thickness(0) };
        sources.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        sources.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        _sourcesCount.Text = ChatPresentation.SourcesCount(0);
        _sourcesCount.FontSize = 12;
        _citations.Height = 220;
        _citations.Padding = new Thickness(6, 8, 6, 8);
        Grid.SetRow(_citations, 0);
        _sourcesEmpty.TextAlignment = TextAlignment.Center;
        _sourcesEmpty.Margin = new Thickness(24);
        _sourcesEmpty.VerticalAlignment = VerticalAlignment.Center;
        _sourcesEmpty.IsHitTestVisible = false;
        Grid.SetRow(_sourcesEmpty, 0);
        var evidenceHost = new StackPanel { Spacing = 6, Padding = new Thickness(14, 10, 14, 14) };
        evidenceHost.Children.Add(Meta("Video frames are not checked, so they may not show the exact moment."));
        evidenceHost.Children.Add(_evidence);
        Grid.SetRow(evidenceHost, 1);
        sources.Children.Add(_citations);
        sources.Children.Add(_sourcesEmpty);
        sources.Children.Add(evidenceHost);
        _sourcesExpander = new Expander { Visibility = Visibility.Collapsed, Header = Row(TextLine("Sources", 12, _text1), _sourcesCount), Content = sources, HorizontalAlignment = HorizontalAlignment.Stretch };
        conversation.Children.Add(_sourcesExpander);
        Inputs.Spacing = 14;
        _stop = ControlButton("Stop response", StopAsync);
        _stop.Visibility = ChatFrontendPolicy.SupportsCancellation ? Visibility.Visible : Visibility.Collapsed;
        Content = null;
        Body.Children.Clear();
        var layout = new Grid();
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Status.Margin = new Thickness(20, 12, 20, 0);
        Status.FontSize = 13;
        Grid.SetRow(_messageScroll, 1);
        layout.Children.Add(_messageScroll);
        layout.Children.Add(Status);
        var compose = new StackPanel { MaxWidth = 880, Padding = new Thickness(20, 12, 20, 20), Spacing = 8 };
        compose.Children.Add(InputHost);
        compose.Children.Add(_stop);
        _composeScroll.Content = compose;
        Grid.SetRow(_composeScroll, 2);
        layout.Children.Add(_composeScroll);
        Content = layout;
        _empty.RegisterPropertyChangedCallback(VisibilityProperty, (_, _) => ArrangeChat());
        ArrangeChat();
        _citations.SelectionChanged += (_, _) => DebugLog.SafeRun("ChatWorkbench.SourceSelected", () =>
        {
            var index = _citations.SelectedIndex;
            _openedSource = index >= 0 && index < _sourceHits.Count ? index : null;
            _evidence.Select(_openedSource is { } opened ? _sourceHits[opened] : null);
            SyncChipStates();
        });
        _citations.ItemClick += (_, e) => DebugLog.SafeRun("ChatWorkbench.SourceClicked", () =>
        {
            if (e.ClickedItem is FrameworkElement { Tag: int position }) OpenSource(position);
        });
    }
    protected override void OnOpened()
    {
        Engine.PropertyChanged += OnEngineChanged;
        AppViewModel.Instance.ChatDraftRequested += OnChatDraftRequested;
        AppViewModel.Instance.ChatScopeChanged += OnChatScopeChanged;
        UseChatDraft();
        SyncScope();
        OpenScanFirst();
        Run(async ct =>
        {
            var id = await ChatConversationStore.LoadOrCreateAsync(Path.Combine(AppPaths.Root, "chat-conversation-id.txt"), ct);
            await UI(() =>
            {
                if (_conversationID != id) _presentation.Invalidate();
                _conversationID = id;
            }, ct);
            await HistoryAsync(ct);
        });
    }
    protected override void OnClosed()
    {
        Engine.PropertyChanged -= OnEngineChanged;
        AppViewModel.Instance.ChatDraftRequested -= OnChatDraftRequested;
        AppViewModel.Instance.ChatScopeChanged -= OnChatScopeChanged;
        CloseScanFirst();
        DisposeSelection();
        _presentation.Invalidate();
        _request.Reset();
        _sendObservation?.Cancel();
    }
    private void OnChatDraftRequested(object? sender, EventArgs e)
        => DebugLog.SafeRun("ChatWorkbench.OnChatDraftRequested", () => DispatcherQueue.TryEnqueue(UseChatDraft));
    private void UseChatDraft()
    {
        if (AppViewModel.Instance.TakeChatDraft() is { } draft) _input.Text = draft;
    }

    internal void FocusComposer() => _input.Focus(FocusState.Programmatic);
    private void SyncSend()
    {
        var text = _input.Text.Trim();
        _send.IsEnabled = _readiness.HasFiles() && text.Length > 0 && _input.Text.Length <= 2000;
        ToolTipService.SetToolTip(_send, _readiness.ChatComposerPlaceholder() ?? (text.Length == 0
            ? "Type a question first"
            : _input.Text.Length > 2000 ? "Shorten the question to 2,000 characters" : "Send"));
    }
    private void BuildEmptyState()
    {
        var title = TextLine("Ask about your files", 36, _text1, "DisplayFontFamily");
        title.TextAlignment = TextAlignment.Center;
        title.TextWrapping = TextWrapping.Wrap;
        var subtitle = Meta("Search your library in everyday language.");
        subtitle.TextAlignment = TextAlignment.Center;
        subtitle.FontSize = 14;
        var mark = new Border
        {
            Width = 50, Height = 50, CornerRadius = new CornerRadius(16),
            Background = _chipActiveFill, HorizontalAlignment = HorizontalAlignment.Center,
            Margin = new Thickness(0, 0, 0, 6),
            Child = new FontIcon { Glyph = "\uE8BD", FontSize = 23, Foreground = _gold },
        };
        _empty.Children.Add(mark);
        _empty.Children.Add(title);
        _empty.Children.Add(subtitle);
        _starters.ColumnDefinitions.Add(new ColumnDefinition());
        _starters.ColumnDefinitions.Add(new ColumnDefinition());
        _starters.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        _starters.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var examples = new[]
        {
            ("\uEB9F", "Find photos from last summer"),
            ("\uE8C8", "How much space do duplicates use?"),
        };
        foreach (var (glyph, suggestion) in examples)
        {
            var row = new Grid { ColumnSpacing = 10 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            row.ColumnDefinitions.Add(new ColumnDefinition());
            var icon = new FontIcon { Glyph = glyph, FontSize = 15, Foreground = _gold };
            var label = TextLine(suggestion, 13, _text2);
            label.TextWrapping = TextWrapping.Wrap;
            label.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(label, 1);
            row.Children.Add(icon);
            row.Children.Add(label);
            var button = Secondary(new Button
            {
                Content = row, MinHeight = 46, Padding = new Thickness(14, 10, 14, 10),
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
                CornerRadius = new CornerRadius(10), Background = _chipFill,
            });
            AutomationProperties.SetName(button, suggestion);
            AutomationProperties.SetHelpText(button, "Puts this question in the message field");
            button.Click += (_, _) => DebugLog.SafeRun("ChatWorkbench.Suggestion", () =>
            {
                _input.Text = suggestion;
                _input.SelectionStart = suggestion.Length;
                FocusComposer();
            });
            Grid.SetColumn(button, _starters.Children.Count);
            _starters.Children.Add(button);
        }
        _starters.SizeChanged += (_, e) =>
        {
            bool narrow = e.NewSize.Width < 600;
            var second = (FrameworkElement)_starters.Children[1];
            Grid.SetColumn(second, narrow ? 0 : 1);
            Grid.SetRow(second, narrow ? 1 : 0);
            foreach (FrameworkElement button in _starters.Children) Grid.SetColumnSpan(button, narrow ? 2 : 1);
        };
    }

    private void ArrangeChat()
    {
        bool welcome = _empty.Visibility == Visibility.Visible && !_request.HasActiveSend;
        _starters.Visibility = welcome && AppViewModel.Instance.ChatScope is null ? Visibility.Visible : Visibility.Collapsed;
        _messageScroll.Visibility = welcome ? Visibility.Collapsed : Visibility.Visible;
        _composeScroll.MaxWidth = welcome ? 760 : 880;
        _composeScroll.VerticalAlignment = welcome ? VerticalAlignment.Center : VerticalAlignment.Bottom;
        Grid.SetRow(_composeScroll, welcome ? 1 : 2);
    }

    private void SyncClear(bool hasContent)
    {
        _clear.Visibility = hasContent ? Visibility.Visible : Visibility.Collapsed;
        _clear.IsEnabled = hasContent;
        ToolTipService.SetToolTip(_clear, hasContent ? "Start a new conversation. This one is deleted." : "Nothing to clear yet");
    }
    protected override void UpdateControls()
    {
        _stop.IsEnabled = ChatFrontendPolicy.SupportsCancellation && _request.CanStop && _request.Generation == Engine.SpawnGeneration;
        _busy.Visibility = _request.HasActiveSend ? Visibility.Visible : Visibility.Collapsed;
        ArrangeChat();
        _actionsHost.Visibility = !_request.HasActiveSend && _actions.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
    private void OnEngineChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName is not (nameof(EngineClient.ChatResponse) or nameof(EngineClient.ChatSend) or nameof(EngineClient.SpawnGeneration))) return;
        DebugLog.SafeRun("ChatWorkbench.OnEngineChanged", () =>
        {
            DebugLog.Info($"[ENGINE-SUB:ChatWorkbench] {e.PropertyName}");
            var response = Engine.ChatResponse;
            var generation = Engine.SpawnGeneration;
            var ct = Lifetime;
            _ = DebugLog.SafeRunAsync("ChatWorkbench.ApplySnapshot", () => UI(() =>
            {
                if (generation != Engine.SpawnGeneration) return;
                if (e.PropertyName == nameof(EngineClient.SpawnGeneration) && _request.Generation != generation)
                {
                    _presentation.Invalidate();
                    _request.Reset();
                    _sendObservation?.Cancel();
                    Status.Text = "FileID restarted. Press Refresh history before sending again.";
                    UpdateControls();
                }
                else if (e.PropertyName == nameof(EngineClient.ChatSend))
                {
                    SynchronizeSend();
                }
                else if (e.PropertyName == nameof(EngineClient.ChatResponse) && response is not null)
                {
                    Apply(response, generation);
                }
            }, ct));
        });
    }
    private void SynchronizeSend()
    {
        var pending = Engine.ChatSend.Request;
        if (pending is not null && pending.ConversationID == _conversationID)
        {
            if (_request.RequestID != pending.RequestID || _request.Generation != Engine.ChatSend.Generation)
            {
                _presentation.Invalidate();
                _request.Reset();
                _request.Begin(pending, Engine.ChatSend.Generation);
            }
        }
        else if (_request.Action == "send" && Engine.ChatSend.LastResponse?.RequestID != _request.RequestID)
        {
            _presentation.Invalidate();
            _request.Reset();
        }

        UpdateControls();
    }
    private string RequireConversation() => _conversationID ?? throw new InvalidOperationException("The saved conversation isn't loaded yet. Reopen Chat to try again.");
    private Task HistoryAsync(CancellationToken ct) => RequestAsync("history", null, ct);
    private async Task ClearAsync(CancellationToken ct)
    {
        if (_request.HasActiveSend || Engine.ChatSend.IsActive) throw new InvalidOperationException("Wait for the answer to finish before clearing.");
        if (!await ConfirmAsync("Start a new conversation?", "This conversation is deleted. Your files are not changed.")) return;
        ct.ThrowIfCancellationRequested();
        await RequestAsync("clear", null, ct);
    }
    private Task SendAsync(CancellationToken ct)
    {
        if (_readiness.ChatComposerPlaceholder() is { } waiting) throw new InvalidOperationException(waiting);
        var text = _input.Text.Trim();
        if (string.IsNullOrWhiteSpace(text) || text.Length > 2000) throw new InvalidOperationException("Type a question of up to 2,000 characters.");
        return RequestAsync("send", text, ct);
    }
    private async Task RequestAsync(string action, string? text, CancellationToken ct)
    {
        var id = RequireConversation();
        await UI(SynchronizeSend, ct);
        await Engine.WaitForReadyAsync(TimeSpan.FromSeconds(30), ct);
        var generation = Engine.SpawnGeneration;
        var context = action == "send" ? ChatActionPolicy.Context(SelectionRegistry.Instance.LibrarySelection, AppViewModel.Instance.FolderPath, PersonSelectionRegistry.Instance.Selection, AppViewModel.Instance.Scope?.Root.Id) : null;
        var scope = action == "send" ? AppViewModel.Instance.ChatScope : null;
        var request = new ChatRequest(Guid.NewGuid().ToString(), id, action, text,
            UseModel: action == "send" && (scope is not null || ChatFrontendPolicy.UseModelForSend(_useModel.IsChecked == true)),
            Context: context, ScopeFileIDs: scope?.FileIDs);
        if (action == "send") BeginScopedSend(request);
        if (action == "history" && _request.HasActiveSend)
        {
            ChatPresentationRevision.HistoryStamp? stamp = null;
            await UI(() => stamp = _presentation.CaptureHistory(request, generation), ct);
            ct.ThrowIfCancellationRequested();
            var history = await Engine.ChatAsync(request, generation, ct);
            await UI(() => _presentation.TryRenderHistory(stamp!.Value, history, _conversationID, Engine.SpawnGeneration, snapshot =>
            {
                Render(snapshot, "history");
                Status.Text = $"History snapshot · {snapshot.Status} · {snapshot.Message}" + (Engine.ChatSend.IsActive ? " · Send remains unconfirmed." : "");
            }), ct);
            return;
        }
        _request.Begin(request, generation);
        if (action is "send" or "clear") RenderActions(Array.Empty<ChatAction>());
        UpdateControls();
        using var observation = CancellationTokenSource.CreateLinkedTokenSource(ct);
        if (action == "send") _sendObservation = observation;
        try
        {
            var response = await Engine.ChatAsync(request, generation, observation.Token);
            await UI(() => Apply(response, generation), ct);
        }
        catch (OperationCanceledException) when (observation.IsCancellationRequested) { }
        finally
        {
            if (ReferenceEquals(_sendObservation, observation)) _sendObservation = null;
            await UI(SynchronizeSend, ct);
        }
    }
    private async Task StopAsync(CancellationToken ct)
    {
        if (!ChatFrontendPolicy.SupportsCancellation) throw new InvalidOperationException("Stopping an answer isn't available on Windows yet. Wait for it to finish.");
        SynchronizeSend();
        var generation = Engine.SpawnGeneration;
        var cancel = _request.Cancel(generation);
        Status.Text = "Stop requested; waiting for the engine to confirm…";
        try
        {
            var response = await Engine.ChatAsync(cancel, generation, ct);
            await UI(() => Apply(response, generation), ct);
        }
        catch
        {
            await UI(() =>
            {
                _presentation.Invalidate();
                _request.CancelFailed();
            }, ct);
            throw;
        }
    }
    private void Apply(ChatResponse response, int generation)
    {
        if (generation != Engine.SpawnGeneration || _conversationID != response.ConversationID) return;
        var action = _request.Action;
        var owner = _request.GetResponseOwner(response, generation);
        if (!_request.Apply(response, generation)) return;
        if (owner == ChatResponseOwner.CancellationAcknowledgement)
        {
            Status.Text = $"Cancellation acknowledged. {response.Message} Waiting for the send's own completion.";
            UpdateControls();
            return;
        }
        if (action != "history") _presentation.Invalidate();
        Status.Text = action == "history" && response.Status == "completed"
            ? string.Empty
            : ChatFrontendPolicy.StatusLine(response);
        Render(response, action);
        if (action == "send") NarrowScope(response);
        if (action == "send" && !WorkbenchRequests.IsChatBusy(response.Status)) _sendObservation?.Cancel();
        if (action == "send" && response.Status == "completed") _input.Text = "";
        UpdateControls();
    }
    private void Render(ChatResponse response, string? action)
    {
        if (response.Status == "error") return;
        RenderMessages(response.Messages);
        _hasMessages = response.Messages.Count > 0;
        SyncReadiness();
        SyncClear(response.Messages.Count > 0 || response.Hits.Count > 0);
        if (ChatFrontendPolicy.ShouldReplaceCitations(action, response))
        {
            RenderSources(response.Hits);
            _sourcesExpander.Visibility = response.Hits.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            _sourcesCount.Text = ChatPresentation.SourcesCount(response.Hits.Count);
            _evidence.Select(null);
            RenderSelection(response.Hits);
        }
        RenderChips(response.Messages);
        if (action is "send" or "clear" || response.Actions is not null) RenderActions(ChatActionPolicy.Runnable(response.Actions));
    }

    /// <summary>Cards are rebuilt only when the set of actions changes, so a running card keeps its state.</summary>
    private void RenderActions(IReadOnlyList<ChatAction> actions)
    {
        var shown = _actionsHost.Children.OfType<ChatActionCard>().Select(card => card.ActionID);
        if (!shown.SequenceEqual(actions.Select(action => action.Id), StringComparer.Ordinal))
        {
            _actionsHost.Children.Clear();
            foreach (var action in actions) _actionsHost.Children.Add(new ChatActionCard(action));
        }
        _actions = actions;
        UpdateControls();
        if (actions.Count == 0) return;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () => DebugLog.SafeRun("ChatWorkbench.ScrollToActions", () =>
            _messageScroll.ChangeView(0, _messageScroll.ScrollableHeight, null, ReducedMotion.Instance.IsReduced)));
    }

    private void RenderMessages(IReadOnlyList<ChatMessage> messages)
    {
        if (!ChatPresentation.ExtendsShown(_messageViews.Select(view => view.ID).ToArray(), messages))
        {
            _messageList.Children.Clear();
            _messageViews.Clear();
        }
        for (var i = 0; i < messages.Count; i++)
        {
            var message = messages[i];
            if (i < _messageViews.Count)
            {
                if (_messageViews[i].Body.Text != message.Text) _messageViews[i].Body.Text = message.Text;
                continue;
            }
            var view = BuildMessage(message);
            _messageViews.Add(view);
            _messageList.Children.Add(view.Root);
        }
        var lastID = messages.Count > 0 ? messages[^1].Id : null;
        if (lastID is null || lastID == _lastScrolledID) return;
        _lastScrolledID = lastID;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () => DebugLog.SafeRun("ChatWorkbench.ScrollToLatest", () =>
            _messageScroll.ChangeView(0, _messageScroll.ScrollableHeight, null, ReducedMotion.Instance.IsReduced)));
    }

    private MessageView BuildMessage(ChatMessage message)
    {
        var user = ChatPresentation.IsUser(message);
        var role = TextLine(ChatPresentation.RoleLabel(message), 13, user ? _text2 : _gold);
        role.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var body = new TextBlock
        {
            Text = message.Text,
            FontSize = 15,
            LineHeight = 22,
            Foreground = _text1,
            TextWrapping = TextWrapping.Wrap,
            IsTextSelectionEnabled = true,
        };
        UseFont(body, "BodyFontFamily");
        var chips = new AdaptiveTiles(4, 180) { ColumnSpacing = 8, RowSpacing = 8, Margin = new Thickness(0, 6, 0, 0), Visibility = Visibility.Collapsed };
        var stack = new StackPanel { Spacing = 6 };
        if (!user) stack.Children.Add(role);
        stack.Children.Add(body);
        stack.Children.Add(chips);
        var root = new Grid { HorizontalAlignment = user ? HorizontalAlignment.Right : HorizontalAlignment.Stretch };
        root.Children.Add(new Border
        {
            CornerRadius = user ? new CornerRadius(16, 16, 4, 16) : new CornerRadius(0),
            Background = user ? _chipFill : null,
            Padding = user ? new Thickness(16, 10, 16, 10) : new Thickness(0),
            Child = stack,
        });
        AutomationProperties.SetName(root, ChatPresentation.RoleLabel(message));
        return new MessageView(message.Id, root, body, chips);
    }

    /// <summary>Citation chips under the latest answer only, at most eight.</summary>
    private void RenderChips(IReadOnlyList<ChatMessage> messages)
    {
        var lastAnswer = ChatPresentation.LastAnswerID(messages);
        var hits = ChatPresentation.ChipHits(_sourceHits);
        foreach (var view in _messageViews)
        {
            if (view.ID != lastAnswer || hits.Count == 0)
            {
                if (view.Chips.Children.Count > 0) view.Chips.Children.Clear();
                view.ChipSource = null;
                view.Chips.Visibility = Visibility.Collapsed;
                continue;
            }
            if (!ReferenceEquals(view.ChipSource, _sourceHits))
            {
                view.Chips.Children.Clear();
                for (var i = 0; i < hits.Count; i++) view.Chips.Children.Add(CitationChip(i, hits[i]));
                view.Chips.ArrangeItems();
                view.ChipSource = _sourceHits;
            }
            view.Chips.Visibility = Visibility.Visible;
        }
        SyncChipStates();
    }

    private Button CitationChip(int position, CatalogHit hit)
    {
        var index = position + 1;
        var number = TextLine($"[{index}]", 11, _gold, "MonoFontFamily");
        number.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var content = new Grid { ColumnSpacing = 8 };
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        content.ColumnDefinitions.Add(new ColumnDefinition());
        number.VerticalAlignment = VerticalAlignment.Center;
        content.Children.Add(number);
        if (hit.Kind is "image" or "video")
        {
            var preview = new Image { Width = 52, Height = 40, Stretch = Stretch.UniformToFill };
            var frame = new Border { CornerRadius = new CornerRadius(5), Child = preview };
            Grid.SetColumn(frame, 1);
            content.Children.Add(frame);
            _ = MediaChoices.LoadAsync(preview, hit.Path, Lifetime);
        }
        var detail = new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center };
        detail.Children.Add(TextLine(HitPresentation.FileName(hit.Path), 13, _text1));
        var meta = ChatPresentation.ChipMeta(hit);
        if (meta.Length > 0) detail.Children.Add(TextLine(meta, 11, _text3));
        Grid.SetColumn(detail, 2);
        content.Children.Add(detail);
        var chip = Ghost(new Button
        {
            Content = content,
            MinHeight = 44,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(8, 6, 8, 6),
            CornerRadius = new CornerRadius(9),
            BorderThickness = new Thickness(1),
            Tag = position,
        });
        chip.Background = _chipFill;
        chip.BorderBrush = _hairlineStrong;
        ToolTipService.SetToolTip(chip, hit.Path);
        AutomationProperties.SetName(chip, HitPresentation.SourceSpoken(index, hit));
        AutomationProperties.SetHelpText(chip, "Opens the file");
        chip.ContextFlyout = RevealMenu(hit.Path);
        chip.Click += (_, _) => DebugLog.SafeRun("ChatWorkbench.Chip", () => OpenSource(position));
        return chip;
    }

    private void SyncChipStates()
    {
        foreach (var view in _messageViews)
        {
            foreach (var child in view.Chips.Children)
            {
                if (child is not Button { Tag: int position } chip) continue;
                var active = _openedSource == position;
                chip.Background = active ? _chipActiveFill : _chipFill;
                chip.BorderBrush = active ? _chipActiveStroke : _hairlineStrong;
            }
        }
    }

    private void RenderSources(IReadOnlyList<CatalogHit> hits)
    {
        _sourceHits = hits;
        _openedSource = null;
        _citations.Items.Clear();
        for (var i = 0; i < hits.Count; i++) _citations.Items.Add(SourceRow(i, hits[i]));
        _sourcesEmpty.Visibility = hits.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
    }

    private Grid SourceRow(int position, CatalogHit hit)
    {
        var index = position + 1;
        var number = TextLine($"[{index}]", 11.5, _gold, "MonoFontFamily");
        number.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        var name = TextLine(HitPresentation.FileName(hit.Path), 12, _text1, "MonoFontFamily");
        name.FontWeight = Microsoft.UI.Text.FontWeights.Medium;
        var text = new StackPanel { Spacing = 3 };
        text.Children.Add(name);
        var meta = HitPresentation.SourceMeta(hit);
        if (meta.Length > 0) text.Children.Add(TextLine(meta, 11.5, HitPresentation.IsSampled(hit) ? _ai : _text3));
        if (!string.IsNullOrWhiteSpace(hit.Text))
        {
            var snippet = TextLine(hit.Text, 12, _text2);
            snippet.TextWrapping = TextWrapping.Wrap;
            snippet.MaxLines = 3;
            text.Children.Add(snippet);
        }
        var row = new Grid { ColumnSpacing = 8, Padding = new Thickness(2, 7, 2, 7), Tag = position };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(30) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        Grid.SetColumn(text, 1);
        row.Children.Add(number);
        row.Children.Add(text);
        AutomationProperties.SetName(row, HitPresentation.SourceSpoken(index, hit));
        AutomationProperties.SetHelpText(row, ("Opens the file. " + hit.Text).Trim());
        ToolTipService.SetToolTip(row, hit.Path);
        row.ContextFlyout = RevealMenu(hit.Path);
        return row;
    }

    private static MenuFlyout RevealMenu(string path)
    {
        var reveal = new MenuFlyoutItem { Text = "Show in Explorer" };
        reveal.Click += (_, _) => DebugLog.SafeRun("ChatWorkbench.Reveal", () => SafeOpen.Reveal(path));
        var menu = new MenuFlyout();
        menu.Items.Add(reveal);
        return menu;
    }

    private void OpenSource(int position)
    {
        if (position < 0 || position >= _sourceHits.Count) return;
        _sourcesExpander.IsExpanded = true;
        _sourcesExpander.StartBringIntoView();
        if (_citations.SelectedIndex != position) _citations.SelectedIndex = position;
        var start = _sourceHits[position].StartSeconds ?? 0;
        _ = DebugLog.SafeRunAsync("ChatWorkbench.OpenSource", () => _evidence.SeekAsync(start));
    }

    private sealed class MessageView(string id, Grid root, TextBlock body, AdaptiveTiles chips)
    {
        public string ID { get; } = id;
        public Grid Root { get; } = root;
        public TextBlock Body { get; } = body;
        public AdaptiveTiles Chips { get; } = chips;
        public IReadOnlyList<CatalogHit>? ChipSource { get; set; }
    }
}
