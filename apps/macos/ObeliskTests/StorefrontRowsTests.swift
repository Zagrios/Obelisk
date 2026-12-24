import XCTest
@testable import Obelisk

final class StorefrontRowsTests: XCTestCase {
    /// The cards on each row, as `StorefrontRows` lays `count` of them out.
    private func rows(of count: Int, limit: Int) -> [Int] {
        let perRow = StorefrontRowSize.cards(of: count, limit: limit)
        return stride(from: 0, to: count, by: perRow).map { min(perRow, count - $0) }
    }

    func testFourStorefrontsShowTwoOverTwoWhereThreeFitARow() {
        XCTAssertEqual(rows(of: 4, limit: 3), [2, 2], "Never three over one")
        XCTAssertEqual(rows(of: 4, limit: 2), [2, 2])
    }

    func testOtherCountsKeepTheirRows() {
        XCTAssertEqual(StorefrontRowSize.cards(of: 1, limit: 3), 3, "A lone card keeps a third of the row")
        XCTAssertEqual(StorefrontRowSize.cards(of: 2, limit: 3), 3)
        XCTAssertEqual(rows(of: 3, limit: 3), [3])
        XCTAssertEqual(rows(of: 3, limit: 2), [2, 1], "The last card takes the whole width")
        XCTAssertEqual(rows(of: 5, limit: 3), [3, 2])
        XCTAssertEqual(rows(of: 7, limit: 3), [3, 3, 1])
        XCTAssertEqual(rows(of: 5, limit: 2), [2, 2, 1])
        XCTAssertEqual(rows(of: 0, limit: 3), [])
    }
}
