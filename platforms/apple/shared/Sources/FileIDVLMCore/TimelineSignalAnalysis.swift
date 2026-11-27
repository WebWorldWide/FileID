import Foundation

package enum TimelineSignalAnalysis {
    package struct Signal: Codable, Sendable, Equatable {
        package let seconds: Double
        package let changeScore: Double
        package init(seconds: Double, changeScore: Double) {
            self.seconds = seconds
            self.changeScore = changeScore
        }
    }
}
