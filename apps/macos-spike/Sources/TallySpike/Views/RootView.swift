// The window's content. Wave 1, agent D owns this file and everything under
// Views/ and Input/.

import SwiftUI

struct RootView: View {
    let backend: any TallyBackend

    var body: some View {
        Text("Tally Spike")
            .frame(minWidth: 760, minHeight: 560)
    }
}
